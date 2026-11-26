//! Smart folders (saved searches evaluated with the rules engine) and inbox
//! webhooks.

use std::collections::HashMap;

use lumen_db::{
    NewEntry,
    entries::{EntryPage, EntryQuery, Filter, decode_cursor, encode_cursor},
};
use lumen_types::{
    Attachment, DateValue, Inbox, InboxItem, Media, MediaKind, Rule, RuleScope, RuleTrigger,
};

use crate::{
    Engine, EngineError, EngineResult, Event,
    rules::{CompiledRule, EntryCtx, SourceCtx},
    sanitize::{html_to_text, sanitize_html, truncate},
};

/// Rows scanned per smart-folder page before giving up on filling it.
const SMART_SCAN_LIMIT: usize = 5000;

fn parse_date(d: &DateValue) -> Option<i64> {
    match d {
        DateValue::Millis(ms) => Some(*ms),
        DateValue::Text(t) => chrono::DateTime::parse_from_rfc3339(t.trim())
            .or_else(|_| chrono::DateTime::parse_from_rfc2822(t.trim()))
            .ok()
            .map(|d| d.timestamp_millis()),
    }
}

fn media_kind(url: &str, kind: Option<&str>) -> MediaKind {
    let k = kind.unwrap_or("").to_ascii_lowercase();
    let path = url
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if k.starts_with("video") || [".mp4", ".webm", ".mov"].iter().any(|e| path.ends_with(e)) {
        MediaKind::Video
    } else {
        MediaKind::Image
    }
}

/// Turn a webhook item into an entry (content sanitised).
pub fn inbox_item_to_entry(item: &InboxItem) -> Result<NewEntry, String> {
    if item.title.as_deref().is_none_or(|t| t.trim().is_empty())
        && item.content.as_deref().is_none_or(|t| t.trim().is_empty())
        && item.url.is_none()
    {
        return Err("an item needs a title, content or url".into());
    }
    let url = item
        .url
        .as_deref()
        .map(str::trim)
        .filter(|u| u.starts_with("http://") || u.starts_with("https://"))
        .map(String::from);
    let base = url.as_deref().and_then(|u| url::Url::parse(u).ok());
    let content = item
        .content
        .as_deref()
        .filter(|c| !c.trim().is_empty())
        .map(|c| {
            if c.contains('<') {
                sanitize_html(c, base.as_ref())
            } else {
                // Plain text: keep paragraphs.
                c.split("\n\n")
                    .map(|p| {
                        format!(
                            "<p>{}</p>",
                            p.trim()
                                .replace('&', "&amp;")
                                .replace('<', "&lt;")
                                .replace('\n', "<br>")
                        )
                    })
                    .collect()
            }
        });
    let description = item
        .description
        .clone()
        .or_else(|| content.as_deref().map(|c| truncate(&html_to_text(c), 300)));
    let guid = item
        .guid
        .clone()
        .filter(|g| !g.trim().is_empty())
        .or_else(|| url.clone())
        .unwrap_or_else(|| {
            format!(
                "inbox:{}",
                lumen_db::entries::dedupe_hash(url.as_deref(), item.title.as_deref())
            )
        });
    Ok(NewEntry {
        guid,
        url,
        title: item
            .title
            .as_deref()
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty()),
        author: item.author.clone(),
        description,
        content_html: content,
        published_at: item.published_at.as_ref().and_then(parse_date),
        media: item
            .media
            .iter()
            .filter(|m| m.url().starts_with("http"))
            .map(|m| Media {
                kind: media_kind(
                    m.url(),
                    match m {
                        lumen_types::InboxMedia::Object { kind, .. } => kind.as_deref(),
                        _ => None,
                    },
                ),
                url: m.url().to_string(),
                mime: None,
                width: None,
                height: None,
                preview_url: None,
                duration_secs: None,
                blurhash: None,
            })
            .collect(),
        attachments: Vec::<Attachment>::new(),
        ..Default::default()
    })
}

/// Constant-time string comparison (webhook secrets).
pub fn secrets_match(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

impl Engine {
    async fn inbox_ctx(&self, inbox: &Inbox) -> EngineResult<SourceCtx> {
        Ok(SourceCtx {
            user_id: self.db().owner_of("inboxes", inbox.id).await?,
            feed_id: None,
            title: inbox.title.clone(),
            view: inbox.view_type,
            ..Default::default()
        })
    }

    /// Store webhook items in an inbox, running new-entry rules. Returns the
    /// ids of new entries.
    pub async fn receive_inbox_items(
        &self,
        handle: &str,
        secret: &str,
        items: &[InboxItem],
    ) -> EngineResult<Vec<i64>> {
        let inbox = self.db().inbox_by_handle(handle).await?;
        if !secrets_match(secret, &inbox.webhook_secret) {
            return Err(EngineError::Unauthorized);
        }
        if items.is_empty() || items.len() > 100 {
            return Err(EngineError::Invalid("send between 1 and 100 items".into()));
        }
        self.store_inbox_items(&inbox, items).await
    }

    /// Store items in an inbox (webhook or mailbox), running new-entry rules.
    pub(crate) async fn store_inbox_items(
        &self,
        inbox: &Inbox,
        items: &[InboxItem],
    ) -> EngineResult<Vec<i64>> {
        if items.is_empty() {
            return Ok(vec![]);
        }
        let mut entries = items
            .iter()
            .enumerate()
            .map(|(i, it)| {
                inbox_item_to_entry(it)
                    .map_err(|e| EngineError::Invalid(format!("item {}: {e}", i + 1)))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let src = self.inbox_ctx(inbox).await?;
        self.rewrite_incoming(&src, &mut entries).await?;
        crate::ai::reading::fill_languages(&mut entries);
        let out = self.db().insert_inbox_entries(inbox.id, &entries).await?;
        self.enqueue_media_probes(&out.inserted).await?;
        let applied = self
            .apply_rules(RuleTrigger::NewEntry, &out.inserted, Some(&src))
            .await?;
        self.enqueue_full_text(&applied.full_text).await?;
        if !out.inserted.is_empty() {
            self.emit_to(src.user_id, Event::InboxUpdated { inbox_id: inbox.id });
        }
        Ok(out.inserted)
    }

    /// A page of a smart folder.
    pub async fn smart_entries(
        &self,
        uid: i64,
        id: i64,
        q: &EntryQuery,
    ) -> EngineResult<EntryPage> {
        self.smart_page(uid, id, q, None).await
    }

    /// A page of a smart folder, only with entries matching `search` when
    /// given.
    pub(crate) async fn smart_page(
        &self,
        uid: i64,
        id: i64,
        q: &EntryQuery,
        search: Option<&str>,
    ) -> EngineResult<EntryPage> {
        self.db().owns("smart_folders", id, uid).await?;
        let folder = self.db().smart_folder(id).await?;
        let rule = CompiledRule::compile(Rule {
            id: 0,
            name: folder.name.clone(),
            enabled: true,
            sort_order: 0.0,
            trigger: RuleTrigger::NewEntry,
            scope: RuleScope::All,
            conditions: folder.query.conditions.clone(),
            operations: vec![],
            created_at: 0,
            updated_at: 0,
        })
        .map_err(EngineError::Invalid)?;
        let limit = q.limit.unwrap_or(50).clamp(1, 500) as usize;
        let mut cursor = match &q.cursor {
            Some(c) => Some(decode_cursor(c)?),
            None => None,
        };
        let mut query = folder.query;
        query.unread_only |= q.filter == Filter::Unread;
        let mut out = vec![];
        let mut cache = HashMap::new();
        let mut scanned = 0;
        let mut exhausted = false;
        while out.len() < limit && scanned < SMART_SCAN_LIMIT {
            let batch = self
                .db()
                .smart_candidates(uid, &query, search, q.sort, cursor, 200)
                .await?;
            if batch.is_empty() {
                exhausted = true;
                break;
            }
            let n = batch.len();
            for (e, ts) in batch {
                scanned += 1;
                cursor = Some((ts, e.id));
                let src = self.source_for(&e, &mut cache).await?;
                if rule.matches(&src, &EntryCtx::from_entry(&e)) {
                    out.push(e.summary());
                    if out.len() == limit {
                        break;
                    }
                }
            }
            if n < 200 && out.len() < limit {
                exhausted = true;
                break;
            }
        }
        let next_cursor = (!exhausted)
            .then(|| cursor.map(|(ts, id)| encode_cursor(ts, id)))
            .flatten();
        Ok(EntryPage {
            entries: out,
            next_cursor,
        })
    }
}
