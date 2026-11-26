//! Tools the chat model can call: Lumen's own (search and read entries, list
//! subscriptions, subscribe, mark read, star, find feeds) plus tools from
//! connected MCP servers.

use lumen_types::{EntryQuery, EntryStatePatch, Filter, SortOrder};
use lumen_types::{Event, SubscribeRequest};
use serde_json::{Value, json};

use super::llm::Tool;
use crate::{Engine, sanitize::truncate};

/// Characters of an entry's text a tool returns at most.
const ENTRY_TEXT_MAX: usize = 15_000;

fn schema(props: Value, required: &[&str]) -> Value {
    json!({
        "type": "object",
        "properties": props,
        "required": required,
        "additionalProperties": false,
    })
}

/// Lumen's built-in tools.
pub fn lumen_tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "search_entries".into(),
            description: "Full-text search over every entry the user has (titles, content, AI summaries). Returns id, title, feed, date and link for each match.".into(),
            schema: schema(
                json!({
                    "query": {"type": "string", "description": "Words to search for"},
                    "limit": {"type": "integer", "description": "Maximum results (default 10, at most 30)"}
                }),
                &["query"],
            ),
        },
        Tool {
            name: "get_entry".into(),
            description: "Read one entry: title, feed, date, link and its text.".into(),
            schema: schema(json!({"id": {"type": "integer"}}), &["id"]),
        },
        Tool {
            name: "list_entries".into(),
            description: "List recent entries, optionally from one feed or folder, only unread or starred ones, or from the last N days. Newest first.".into(),
            schema: schema(
                json!({
                    "feed_id": {"type": "integer"},
                    "folder_id": {"type": "integer"},
                    "filter": {"type": "string", "enum": ["all", "unread", "starred", "read_later"]},
                    "since_days": {"type": "integer", "description": "Only entries published in the last N days"},
                    "limit": {"type": "integer", "description": "Maximum results (default 20, at most 50)"}
                }),
                &[],
            ),
        },
        Tool {
            name: "list_subscriptions".into(),
            description: "The user's folders and feeds (ids, titles, site, unread counts).".into(),
            schema: schema(json!({}), &[]),
        },
        Tool {
            name: "find_feeds".into(),
            description: "Find feeds to follow: give a website address to discover its feeds, or words to search the RSSHub route catalogue (sites without feeds).".into(),
            schema: schema(
                json!({
                    "url": {"type": "string", "description": "A website address"},
                    "query": {"type": "string", "description": "Words describing a site or topic"}
                }),
                &[],
            ),
        },
        Tool {
            name: "subscribe".into(),
            description: "Follow a feed. Only call this after the user has agreed to follow it.".into(),
            schema: schema(
                json!({
                    "url": {"type": "string", "description": "Feed or site address, or rsshub://route"},
                    "folder_id": {"type": "integer"}
                }),
                &["url"],
            ),
        },
        Tool {
            name: "mark_read".into(),
            description: "Mark entries read or unread.".into(),
            schema: schema(
                json!({
                    "entry_ids": {"type": "array", "items": {"type": "integer"}},
                    "read": {"type": "boolean", "description": "false to mark unread (default true)"}
                }),
                &["entry_ids"],
            ),
        },
        Tool {
            name: "star".into(),
            description: "Star or unstar entries.".into(),
            schema: schema(
                json!({
                    "entry_ids": {"type": "array", "items": {"type": "integer"}},
                    "starred": {"type": "boolean", "description": "false to unstar (default true)"}
                }),
                &["entry_ids"],
            ),
        },
    ]
}

/// Check required properties and basic types against a tool's schema.
pub fn validate_input(schema: &Value, input: &Value) -> Result<(), String> {
    let Some(obj) = input.as_object() else {
        return Err("the arguments must be a JSON object".into());
    };
    for r in schema["required"].as_array().into_iter().flatten() {
        if let Some(k) = r.as_str()
            && !obj.contains_key(k)
        {
            return Err(format!("missing required argument `{k}`"));
        }
    }
    if let Some(props) = schema["properties"].as_object() {
        for (k, v) in obj {
            let Some(p) = props.get(k) else {
                continue;
            };
            let ok = match p["type"].as_str() {
                Some("integer") => v.is_i64() || v.is_u64(),
                Some("string") => v.is_string(),
                Some("boolean") => v.is_boolean(),
                Some("array") => v.is_array(),
                Some("object") => v.is_object(),
                _ => true,
            };
            if !ok {
                return Err(format!("argument `{k}` has the wrong type"));
            }
        }
    }
    Ok(())
}

fn ids(v: &Value) -> Vec<i64> {
    v.as_array()
        .map(|a| a.iter().filter_map(Value::as_i64).take(500).collect())
        .unwrap_or_default()
}

impl Engine {
    async fn feed_title(&self, feed_id: Option<i64>) -> String {
        match feed_id {
            Some(f) => self
                .db()
                .feed(f)
                .await
                .map(|f| f.display_title().to_string())
                .unwrap_or_default(),
            None => String::new(),
        }
    }

    /// Run one of Lumen's tools. `Err` is reported to the model as a tool error.
    pub async fn run_lumen_tool(
        &self,
        uid: i64,
        name: &str,
        input: &Value,
    ) -> Result<String, String> {
        let s = |e: crate::EngineError| e.to_string();
        let d = |e: lumen_db::DbError| e.to_string();
        let out = match name {
            "search_entries" => {
                let q = input["query"].as_str().unwrap_or("").trim();
                if q.is_empty() {
                    return Err("give some words to search for".into());
                }
                let limit = input["limit"].as_i64().unwrap_or(10).clamp(1, 30);
                let all = lumen_db::entries::EntryQuery {
                    limit: Some(limit),
                    ..Default::default()
                };
                let hits = self.search_entries(uid, q, &all).await.map_err(s)?;
                let mut rows = vec![];
                for h in hits {
                    rows.push(json!({
                        "id": h.entry.id,
                        "title": h.entry.title,
                        "feed": self.feed_title(h.entry.feed_id).await,
                        "published_at": h.entry.published_at.and_then(chrono::DateTime::from_timestamp_millis).map(|t| t.to_rfc3339()),
                        "link": format!("/entry/{}", h.entry.id),
                        "unread": h.entry.read_at.is_none(),
                    }));
                }
                json!({"results": rows})
            }
            "get_entry" => {
                let id = input["id"].as_i64().ok_or("give an entry id")?;
                self.db().owns("entries", id, uid).await.map_err(d)?;
                let e = self.db().entry(id).await.map_err(d)?;
                json!({
                    "id": e.id,
                    "title": e.title,
                    "feed": self.feed_title(e.feed_id).await,
                    "author": e.author,
                    "url": e.url,
                    "link": format!("/entry/{}", e.id),
                    "published_at": e.published_at.and_then(chrono::DateTime::from_timestamp_millis).map(|t| t.to_rfc3339()),
                    "text": truncate(&super::reading::entry_text(&e), ENTRY_TEXT_MAX),
                })
            }
            "list_entries" => {
                let filter = match input["filter"].as_str() {
                    Some("unread") => Filter::Unread,
                    Some("starred") => Filter::Starred,
                    Some("read_later") => Filter::ReadLater,
                    _ => Filter::All,
                };
                let limit = input["limit"].as_i64().unwrap_or(20).clamp(1, 50);
                let since = input["since_days"]
                    .as_i64()
                    .map(|d| lumen_db::now_ms() - d.clamp(1, 3650) * 86_400_000);
                let page = self
                    .db()
                    .list_entries(
                        uid,
                        &EntryQuery {
                            feed_id: input["feed_id"].as_i64(),
                            folder_id: input["folder_id"].as_i64(),
                            filter,
                            sort: SortOrder::Newest,
                            limit: Some(if since.is_some() { 200 } else { limit }),
                            ..Default::default()
                        },
                    )
                    .await
                    .map_err(d)?;
                let mut rows = vec![];
                for e in page
                    .entries
                    .into_iter()
                    .filter(|e| since.is_none_or(|t| e.published_at.unwrap_or(e.inserted_at) >= t))
                {
                    if rows.len() as i64 >= limit {
                        break;
                    }
                    rows.push(json!({
                        "id": e.id,
                        "title": e.title,
                        "feed": self.feed_title(e.feed_id).await,
                        "description": e.description.as_deref().map(|t| truncate(t, 240)),
                        "published_at": e.published_at.and_then(chrono::DateTime::from_timestamp_millis).map(|t| t.to_rfc3339()),
                        "link": format!("/entry/{}", e.id),
                        "unread": e.read_at.is_none(),
                    }));
                }
                json!({"entries": rows})
            }
            "list_subscriptions" => {
                let tree = self.db().tree(uid).await.map_err(d)?;
                fn feeds(f: &[lumen_types::FeedWithCount]) -> Vec<Value> {
                    f.iter()
                        .map(|x| json!({"id": x.feed.id, "title": x.feed.display_title(), "site": x.feed.site_url, "unread": x.unread}))
                        .collect()
                }
                fn folders(nodes: &[lumen_types::FolderNode]) -> Vec<Value> {
                    nodes
                        .iter()
                        .map(|n| json!({"id": n.folder.id, "name": n.folder.name, "unread": n.unread, "folders": folders(&n.children), "feeds": feeds(&n.feeds)}))
                        .collect()
                }
                json!({"folders": folders(&tree.folders), "feeds": feeds(&tree.feeds), "total_unread": tree.total_unread})
            }
            "find_feeds" => {
                if let Some(url) = input["url"].as_str().filter(|u| !u.trim().is_empty()) {
                    let found = self.discover(url).await.map_err(s)?;
                    json!({"feeds": found})
                } else if let Some(q) = input["query"].as_str().filter(|q| !q.trim().is_empty()) {
                    let all = self.rsshub_catalogue().await.map_err(s)?;
                    let found = crate::rsshub::search(&all, q, None, None, 15);
                    let routes: Vec<Value> = found
                        .routes
                        .iter()
                        .map(|r| json!({
                            "name": format!("{} – {}", r.namespace_name, r.name),
                            "route": r.path,
                            "example": r.example.as_ref().map(|e| format!("rsshub://{}", e.trim_start_matches('/'))),
                            "site": r.url,
                        }))
                        .collect();
                    json!({"rsshub_routes": routes, "note": "Routes with :parameters need values; examples can be followed as they are."})
                } else {
                    return Err("give a website `url` or a `query`".into());
                }
            }
            "subscribe" => {
                let url = input["url"].as_str().unwrap_or("").trim().to_string();
                if url.is_empty() {
                    return Err("give the feed address".into());
                }
                let feed = self
                    .subscribe(
                        uid,
                        SubscribeRequest {
                            url,
                            folder_id: input["folder_id"].as_i64(),
                            title: None,
                            view_type: None,
                            hide_from_timeline: false,
                            scrape: None,
                        },
                    )
                    .await
                    .map_err(s)?;
                json!({"subscribed": {"id": feed.id, "title": feed.display_title(), "url": feed.url}})
            }
            "mark_read" | "star" => {
                let ids = ids(&input["entry_ids"]);
                if ids.is_empty() {
                    return Err("give entry ids".into());
                }
                let patch = if name == "mark_read" {
                    EntryStatePatch {
                        ids,
                        read: Some(input["read"].as_bool().unwrap_or(true)),
                        ..Default::default()
                    }
                } else {
                    EntryStatePatch {
                        ids,
                        starred: Some(input["starred"].as_bool().unwrap_or(true)),
                        ..Default::default()
                    }
                };
                let n = self.db().set_entry_state(uid, &patch).await.map_err(d)?;
                self.emit_to(Some(uid), Event::UnreadChanged);
                json!({"changed": n})
            }
            other => return Err(format!("unknown tool `{other}`")),
        };
        Ok(out.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_validation() {
        let tools = lumen_tools();
        let search = &tools[0].schema;
        assert!(validate_input(search, &json!({"query": "x"})).is_ok());
        assert!(
            validate_input(search, &json!({}))
                .unwrap_err()
                .contains("query")
        );
        assert!(
            validate_input(search, &json!({"query": 3}))
                .unwrap_err()
                .contains("wrong type")
        );
        assert!(validate_input(search, &json!([1])).is_err());
        for t in &tools {
            assert!(t.name.len() <= 64 && t.schema["additionalProperties"] == false);
        }
    }
}
