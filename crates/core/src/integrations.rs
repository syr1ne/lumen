//! Integrations: send an entry to another service. Settings live in the
//! `integrations` table (secrets encrypted with the engine's key); custom
//! integrations are HTTP or URL-scheme templates with placeholders.

use std::{collections::BTreeMap, time::Duration};

use lumen_db::{
    Entry, Feed,
    integrations::{CustomIntegration, CustomIntegrationInput, CustomKind, IntegrationRow},
};
use lumen_types::{
    INTEGRATIONS, InputKind, IntegrationInput, IntegrationState, IntegrationsExport,
    RenderedRequest, SaveResult, integration_spec,
};
use regex::Regex;
use reqwest::{Method, header};
use serde_json::{Value, json};

use crate::{Engine, EngineError, EngineResult, sanitize::html_to_text};

const TIMEOUT: Duration = Duration::from_secs(25);

fn invalid(m: impl Into<String>) -> EngineError {
    EngineError::Invalid(m.into())
}

/// Everything templates and senders need about an entry.
pub struct EntryInfo {
    pub entry: Entry,
    pub feed: Option<Feed>,
    pub folder_path: String,
    pub markdown: String,
    pub selection: Option<String>,
}

impl EntryInfo {
    fn title(&self) -> String {
        self.entry
            .title
            .clone()
            .unwrap_or_else(|| "Untitled".into())
    }
    fn url(&self) -> String {
        self.entry.url.clone().unwrap_or_default()
    }
    fn html(&self) -> String {
        self.entry
            .content_readable
            .clone()
            .or_else(|| self.entry.content_html.clone())
            .or_else(|| self.entry.description.clone())
            .unwrap_or_default()
    }
    fn published_iso(&self) -> String {
        self.entry
            .published_at
            .and_then(chrono::DateTime::from_timestamp_millis)
            .map(|d| d.to_rfc3339())
            .unwrap_or_default()
    }

    /// Value of a template placeholder (without brackets).
    pub fn placeholder(&self, name: &str) -> Option<String> {
        Some(match name {
            "title" => self.title(),
            "url" => self.url(),
            "description" => self.entry.description.clone().unwrap_or_default(),
            "content_html" => self.html(),
            "content_markdown" => self.markdown.clone(),
            "summary" => self.entry.ai_summary.clone().unwrap_or_default(),
            "author" => self.entry.author.clone().unwrap_or_default(),
            "published_at" => self.published_iso(),
            "feed_title" => self
                .feed
                .as_ref()
                .map(|f| f.display_title().to_string())
                .unwrap_or_default(),
            "feed_url" => self
                .feed
                .as_ref()
                .map(|f| f.url.clone())
                .unwrap_or_default(),
            "folder_path" => self.folder_path.clone(),
            "tags" => self.entry.categories.join(", "),
            "entry_id" => self.entry.id.to_string(),
            "selection" => self.selection.clone().unwrap_or_default(),
            _ => return None,
        })
    }
}

/// How placeholder values are escaped for where they appear.
#[derive(Clone, Copy, PartialEq)]
pub enum Escape {
    Url,
    Json,
    Raw,
    Header,
}

/// Replace `[name]` placeholders. Unknown ones are left as they are.
pub fn render(template: &str, info: &EntryInfo, esc: Escape) -> String {
    let re = Regex::new(r"\[([a-z_]+)\]").expect("static regex");
    re.replace_all(template, |c: &regex::Captures| {
        let Some(v) = info.placeholder(&c[1]) else {
            return c[0].to_string();
        };
        match esc {
            Escape::Url => lumen_types::encode_component(&v),
            Escape::Json => {
                let s = serde_json::to_string(&v).unwrap_or_default();
                s[1..s.len() - 1].to_string()
            }
            Escape::Header => v.replace(['\r', '\n'], " "),
            Escape::Raw => v,
        }
    })
    .into_owned()
}

/// Render a custom integration for an entry.
/// The app scheme a URL starts with (`obsidian`, `things`…): a strict RFC
/// 3986 scheme right at the start, and never one that runs code or reads
/// files.
fn app_scheme(url: &str) -> Option<String> {
    let (scheme, _) = url.split_once(':')?;
    let mut chars = scheme.chars();
    let ok = chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c));
    let scheme = scheme.to_ascii_lowercase();
    (ok && !["javascript", "data", "vbscript", "file", "blob", "about"].contains(&scheme.as_str()))
        .then_some(scheme)
}

pub fn render_custom(c: &CustomIntegration, info: &EntryInfo) -> RenderedRequest {
    let t = &c.template;
    let body_esc = if t.body.trim_start().starts_with(['{', '[']) {
        Escape::Json
    } else {
        Escape::Raw
    };
    RenderedRequest {
        method: if t.method.is_empty() {
            "POST".into()
        } else {
            t.method.to_uppercase()
        },
        url: render(&t.url, info, Escape::Url),
        headers: t
            .headers
            .iter()
            .filter(|(k, _)| !k.trim().is_empty())
            .map(|(k, v)| (k.trim().to_string(), render(v, info, Escape::Header)))
            .collect(),
        body: render(&t.body, info, body_esc),
    }
}

/// Torrent files and magnet links in an entry.
fn torrents(e: &Entry) -> Vec<String> {
    let mut out: Vec<String> = e
        .attachments
        .iter()
        .filter(|a| {
            a.mime.as_deref() == Some("application/x-bittorrent")
                || a.url
                    .split(['?', '#'])
                    .next()
                    .unwrap_or("")
                    .ends_with(".torrent")
                || a.url.starts_with("magnet:")
        })
        .map(|a| a.url.clone())
        .collect();
    let re = Regex::new(r#"magnet:\?[^"'<>\s]+"#).expect("static regex");
    for body in [
        e.content_html.as_deref(),
        e.description.as_deref(),
        e.url.as_deref(),
    ]
    .into_iter()
    .flatten()
    {
        for m in re.find_iter(body) {
            let link = m.as_str().replace("&amp;", "&");
            if !out.contains(&link) {
                out.push(link);
            }
        }
    }
    out
}

fn check_url(field: &str, v: &str) -> EngineResult<()> {
    match url::Url::parse(v) {
        Ok(u) if matches!(u.scheme(), "http" | "https") => Ok(()),
        _ => Err(invalid(format!("{field} must be an http(s) address"))),
    }
}

/// Settings of one integration, decrypted.
struct Settings {
    config: BTreeMap<String, Value>,
    secrets: BTreeMap<String, String>,
}

impl Settings {
    fn get(&self, k: &str) -> Option<String> {
        self.secrets
            .get(k)
            .cloned()
            .filter(|s| !s.is_empty())
            .or_else(|| {
                self.config.get(k).and_then(|v| match v {
                    Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
                    Value::Number(n) => Some(n.to_string()),
                    Value::Bool(b) => Some(b.to_string()),
                    _ => None,
                })
            })
    }
    fn need(&self, k: &str, label: &str) -> EngineResult<String> {
        self.get(k)
            .ok_or_else(|| invalid(format!("set the {label} in Settings › Integrations first")))
    }
    fn base(&self, k: &str) -> EngineResult<String> {
        Ok(self
            .need(k, "server address")?
            .trim_end_matches('/')
            .to_string())
    }
    fn flag(&self, k: &str) -> bool {
        matches!(self.config.get(k), Some(Value::Bool(true)))
    }
}

async fn ok_json(resp: reqwest::Response, service: &str) -> EngineResult<Value> {
    let status = resp.status();
    let text = crate::net::text_limited(resp, crate::net::BODY_LIMIT)
        .await
        .unwrap_or_default();
    if !status.is_success() {
        let hint = match status.as_u16() {
            401 | 403 => " (check the token or password)",
            404 => " (check the address)",
            _ => "",
        };
        return Err(invalid(format!(
            "{service} answered {status}{hint}: {}",
            text.chars().take(160).collect::<String>()
        )));
    }
    Ok(serde_json::from_str(&text).unwrap_or(Value::Null))
}

impl Engine {
    async fn integration_settings(&self, uid: i64, kind: &str) -> EngineResult<(bool, Settings)> {
        let row = self
            .db()
            .integration_row(uid, kind)
            .await?
            .unwrap_or_default();
        let config: BTreeMap<String, Value> =
            serde_json::from_str(&row.config_json).unwrap_or_default();
        let secrets = row
            .secrets_enc
            .as_deref()
            .and_then(|b| self.unseal(b))
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        Ok((row.enabled, Settings { config, secrets }))
    }

    /// Every built-in integration with its (non-secret) settings.
    pub async fn integration_states(&self, uid: i64) -> EngineResult<Vec<IntegrationState>> {
        let mut out = vec![];
        for spec in INTEGRATIONS {
            let (enabled, s) = self.integration_settings(uid, spec.kind).await?;
            let configured = spec
                .fields
                .iter()
                .filter(|f| f.required)
                .all(|f| s.get(f.key).is_some());
            out.push(IntegrationState {
                kind: spec.kind.into(),
                enabled,
                config: s.config.clone(),
                secrets_set: s
                    .secrets
                    .iter()
                    .filter(|(_, v)| !v.is_empty())
                    .map(|(k, _)| k.clone())
                    .collect(),
                configured,
            });
        }
        Ok(out)
    }

    pub async fn save_integration(
        &self,
        uid: i64,
        kind: &str,
        input: &IntegrationInput,
    ) -> EngineResult<IntegrationState> {
        let spec = integration_spec(kind)
            .ok_or_else(|| invalid(format!("unknown integration “{kind}”")))?;
        let (_, current) = self.integration_settings(uid, kind).await?;
        let mut config = BTreeMap::new();
        let mut secrets = current.secrets.clone();
        for field in spec.fields {
            match field.kind {
                InputKind::Secret => match input.secrets.get(field.key) {
                    Some(v) if v.is_empty() => {
                        secrets.remove(field.key);
                    }
                    Some(v) => {
                        secrets.insert(field.key.into(), v.trim().to_string());
                    }
                    None => {}
                },
                _ => {
                    if let Some(v) = input.config.get(field.key).filter(|v| !v.is_null()) {
                        if field.kind == InputKind::Url
                            && let Some(s) = v.as_str().filter(|s| !s.trim().is_empty())
                        {
                            check_url(field.label, s.trim())?;
                        }
                        config.insert(field.key.to_string(), v.clone());
                    }
                }
            }
        }
        let next = Settings {
            config: config.clone(),
            secrets: secrets.clone(),
        };
        if input.enabled {
            for field in spec.fields.iter().filter(|f| f.required) {
                if next.get(field.key).is_none() {
                    return Err(invalid(format!("{} needs “{}”", spec.label, field.label)));
                }
            }
        }
        let secrets_enc = (!secrets.is_empty())
            .then(|| self.seal(&serde_json::to_string(&secrets).unwrap_or_default()));
        self.db()
            .save_integration_row(
                uid,
                &IntegrationRow {
                    kind: kind.into(),
                    enabled: input.enabled,
                    config_json: serde_json::to_string(&config).unwrap_or_else(|_| "{}".into()),
                    secrets_enc,
                },
            )
            .await?;
        Ok(self
            .integration_states(uid)
            .await?
            .into_iter()
            .find(|s| s.kind == kind)
            .expect("known kind"))
    }

    async fn entry_info(
        &self,
        uid: i64,
        entry_id: i64,
        selection: Option<String>,
    ) -> EngineResult<EntryInfo> {
        self.db().owns("entries", entry_id, uid).await?;
        let mut entry = self.db().entry(entry_id).await?;
        // "Send the AI summary to integrations": it becomes the description.
        if let Some(sum) = entry.ai_summary.clone().filter(|s| !s.trim().is_empty())
            && self.ai_settings(uid).await?.summary_as_description
        {
            entry.description = Some(sum);
        }
        let feed = match entry.feed_id {
            Some(id) => self.db().feed(id).await.ok(),
            None => None,
        };
        let mut path = vec![];
        let mut cur = feed.as_ref().and_then(|f| f.folder_id);
        while let Some(id) = cur {
            if path.len() > 32 {
                break;
            }
            let Ok(folder) = self.db().folder(id).await else {
                break;
            };
            path.push(folder.name.clone());
            cur = folder.parent_id;
        }
        path.reverse();
        let html = entry
            .content_readable
            .clone()
            .or_else(|| entry.content_html.clone())
            .or_else(|| entry.description.clone())
            .unwrap_or_default();
        let markdown = tokio::task::spawn_blocking(move || {
            htmd::convert(&html).unwrap_or_else(|_| html_to_text(&html))
        })
        .await
        .unwrap_or_default();
        Ok(EntryInfo {
            entry,
            feed,
            folder_path: path.join("/"),
            markdown,
            selection: selection.filter(|s| !s.trim().is_empty()),
        })
    }

    /// Send an entry to a built-in integration.
    pub async fn save_to(
        &self,
        uid: i64,
        kind: &str,
        entry_id: i64,
        selection: Option<String>,
    ) -> EngineResult<SaveResult> {
        let spec = integration_spec(kind)
            .ok_or_else(|| invalid(format!("unknown integration “{kind}”")))?;
        let (enabled, s) = self.integration_settings(uid, kind).await?;
        if !enabled {
            return Err(invalid(format!(
                "{} is turned off in Settings › Integrations",
                spec.label
            )));
        }
        let info = self.entry_info(uid, entry_id, selection).await?;
        let (_, client) = self.media_client().await?;
        let send = |r: reqwest::RequestBuilder| async move {
            r.timeout(TIMEOUT)
                .send()
                .await
                .map_err(|e| invalid(format!("couldn't reach {}: {e}", spec.label)))
        };
        let done = |m: &str| SaveResult {
            message: format!("{m} {}", spec.label),
            ..Default::default()
        };
        let need_url = || {
            if info.url().is_empty() {
                Err(invalid("this entry has no link to save"))
            } else {
                Ok(info.url())
            }
        };
        match kind {
            "readwise" => {
                let v = ok_json(
                    send(client.post("https://readwise.io/api/v3/save/")
                        .header(header::AUTHORIZATION, format!("Token {}", s.need("token", "access token")?))
                        .json(&json!({ "url": need_url()?, "title": info.title(), "author": info.entry.author,
                            "published_date": info.published_iso(), "html": info.html(), "saved_using": "Lumen" })))
                    .await?,
                    spec.label,
                )
                .await?;
                Ok(SaveResult {
                    view_url: v["url"].as_str().map(String::from),
                    ..done("Saved to")
                })
            }
            "instapaper" => {
                let resp = send(
                    client
                        .post("https://www.instapaper.com/api/add")
                        .basic_auth(s.need("username", "username")?, s.get("password"))
                        .form(&[
                            ("url", need_url()?),
                            ("title", info.title()),
                            ("selection", info.selection.clone().unwrap_or_default()),
                        ]),
                )
                .await?;
                ok_json(resp, spec.label).await?;
                Ok(done("Added to"))
            }
            "wallabag" => {
                let base = s.base("url")?;
                let token = ok_json(
                    send(client.post(format!("{base}/oauth/v2/token")).form(&[
                        ("grant_type", "password".to_string()),
                        ("client_id", s.need("client_id", "client ID")?),
                        ("client_secret", s.need("client_secret", "client secret")?),
                        ("username", s.need("username", "username")?),
                        ("password", s.need("password", "password")?),
                    ]))
                    .await?,
                    spec.label,
                )
                .await?;
                let access = token["access_token"]
                    .as_str()
                    .ok_or_else(|| invalid("wallabag didn't return an access token"))?;
                let v = ok_json(
                    send(client.post(format!("{base}/api/entries.json")).bearer_auth(access)
                        .json(&json!({ "url": need_url()?, "title": info.title(), "tags": info.entry.categories.join(",") })))
                    .await?,
                    spec.label,
                )
                .await?;
                Ok(SaveResult {
                    view_url: v["id"].as_i64().map(|id| format!("{base}/view/{id}")),
                    ..done("Saved to")
                })
            }
            "readeck" => {
                let base = s.base("url")?;
                let resp = send(client.post(format!("{base}/api/bookmarks")).bearer_auth(s.need("token", "API token")?)
                    .json(&json!({ "url": need_url()?, "title": info.title(), "labels": info.entry.categories })))
                .await?;
                let location = resp
                    .headers()
                    .get("bookmark-id")
                    .and_then(|v| v.to_str().ok())
                    .map(|id| format!("{base}/bookmarks/{id}"));
                ok_json(resp, spec.label).await?;
                Ok(SaveResult {
                    view_url: location,
                    ..done("Saved to")
                })
            }
            "linkding" => {
                let base = s.base("url")?;
                let tags: Vec<String> = s
                    .get("tags")
                    .unwrap_or_default()
                    .split_whitespace()
                    .map(String::from)
                    .collect();
                ok_json(
                    send(client.post(format!("{base}/api/bookmarks/"))
                        .header(header::AUTHORIZATION, format!("Token {}", s.need("token", "API token")?))
                        .json(&json!({ "url": need_url()?, "title": info.title(), "description": info.entry.description, "tag_names": tags })))
                    .await?,
                    spec.label,
                )
                .await?;
                Ok(SaveResult {
                    view_url: Some(format!("{base}/bookmarks")),
                    ..done("Saved to")
                })
            }
            "karakeep" => {
                let base = s.base("url")?;
                let v = ok_json(
                    send(client.post(format!("{base}/api/v1/bookmarks")).bearer_auth(s.need("token", "API key")?)
                        .json(&json!({ "type": "link", "url": need_url()?, "title": info.title() })))
                    .await?,
                    spec.label,
                )
                .await?;
                Ok(SaveResult {
                    view_url: v["id"]
                        .as_str()
                        .map(|id| format!("{base}/dashboard/preview/{id}")),
                    ..done("Saved to")
                })
            }
            "cubox" => {
                let api = s.need("api_url", "API link")?;
                check_url("The Cubox API link", &api)?;
                let memo = s.flag("auto_memo") && info.selection.is_some();
                let body = if memo {
                    json!({ "type": "memo", "content": info.selection, "title": info.title(), "description": info.url(), "folder": s.get("folder") })
                } else {
                    json!({ "type": "url", "content": need_url()?, "title": info.title(), "description": info.entry.description,
                        "tags": info.entry.categories, "folder": s.get("folder") })
                };
                let v = ok_json(send(client.post(api).json(&body)).await?, spec.label).await?;
                if v["code"].as_i64().is_some_and(|c| c != 200) {
                    return Err(invalid(format!(
                        "Cubox refused: {}",
                        v["message"].as_str().unwrap_or("unknown error")
                    )));
                }
                Ok(done(if memo { "Saved a memo to" } else { "Saved to" }))
            }
            "obsidian" => {
                let vault = s.need("vault", "vault name")?;
                let name: String = info
                    .title()
                    .chars()
                    .map(|c| {
                        if r#"\/:*?"<>|#^[]"#.contains(c) {
                            ' '
                        } else {
                            c
                        }
                    })
                    .collect();
                let file = match s.get("folder") {
                    Some(f) => format!("{}/{}", f.trim_matches('/'), name.trim()),
                    None => name.trim().to_string(),
                };
                let note = format!(
                    "---\ntitle: \"{}\"\nsource: {}\nauthor: \"{}\"\npublished: {}\nfeed: \"{}\"\n---\n\n{}\n",
                    info.title().replace('"', "'"),
                    info.url(),
                    info.entry
                        .author
                        .clone()
                        .unwrap_or_default()
                        .replace('"', "'"),
                    info.published_iso(),
                    info.placeholder("feed_title")
                        .unwrap_or_default()
                        .replace('"', "'"),
                    info.markdown
                );
                let enc = lumen_types::encode_component;
                Ok(SaveResult {
                    open_url: Some(format!(
                        "obsidian://new?vault={}&file={}&content={}",
                        enc(&vault),
                        enc(&file),
                        enc(&note)
                    )),
                    ..done("Opening")
                })
            }
            "notion" => {
                let token = s.need("token", "integration secret")?;
                let db = s.need("database_id", "database")?;
                let title_prop = s.get("title_property").unwrap_or_else(|| "Name".into());
                let mut props = json!({ title_prop: { "title": [{ "text": { "content": info.title().chars().take(1900).collect::<String>() } }] } });
                if let Some(p) = s.get("url_property") {
                    props[p] = json!({ "url": info.entry.url });
                }
                let blocks: Vec<Value> = info
                    .markdown
                    .split("\n\n")
                    .map(str::trim)
                    .filter(|p| !p.is_empty())
                    .take(90)
                    .map(|p| json!({ "object": "block", "type": "paragraph",
                        "paragraph": { "rich_text": [{ "type": "text", "text": { "content": p.chars().take(1900).collect::<String>() } }] } }))
                    .collect();
                let v = ok_json(
                    send(client.post("https://api.notion.com/v1/pages").bearer_auth(token).header("Notion-Version", "2022-06-28")
                        .json(&json!({ "parent": { "database_id": db }, "properties": props, "children": blocks })))
                    .await?,
                    spec.label,
                )
                .await?;
                Ok(SaveResult {
                    view_url: v["url"].as_str().map(String::from),
                    ..done("Saved to")
                })
            }
            "outline" => {
                let base = s.base("url")?;
                let text = format!("{}\n\n[Source]({})", info.markdown, info.url());
                let v = ok_json(
                    send(client.post(format!("{base}/api/documents.create")).bearer_auth(s.need("token", "API key")?)
                        .json(&json!({ "title": info.title(), "text": text, "collectionId": s.need("collection", "collection")?, "publish": true })))
                    .await?,
                    spec.label,
                )
                .await?;
                Ok(SaveResult {
                    view_url: v["data"]["url"].as_str().map(|u| format!("{base}{u}")),
                    ..done("Saved to")
                })
            }
            "zotero" => {
                let user = s.need("user_id", "user ID")?;
                let item = json!([{ "itemType": "webpage", "title": info.title(), "url": info.url(),
                    "websiteTitle": info.placeholder("feed_title"), "date": info.published_iso(),
                    "accessDate": chrono::Utc::now().format("%Y-%m-%d").to_string(),
                    "abstractNote": info.entry.description,
                    "creators": info.entry.author.as_ref().map(|a| vec![json!({ "creatorType": "author", "name": a })]).unwrap_or_default(),
                    "tags": info.entry.categories.iter().map(|t| json!({ "tag": t })).collect::<Vec<_>>() }]);
                let resp = send(
                    client
                        .post(format!("https://api.zotero.org/users/{user}/items"))
                        .header("Zotero-API-Key", s.need("token", "API key")?)
                        .json(&item),
                )
                .await?;
                match resp.status().as_u16() {
                    409 => {
                        return Err(invalid(
                            "your Zotero library is locked; try again in a moment",
                        ));
                    }
                    412 => return Err(invalid("Zotero reported a version conflict; try again")),
                    413 => {
                        return Err(invalid(
                            "Zotero says there are too many items in this request",
                        ));
                    }
                    _ => {}
                }
                let v = ok_json(resp, spec.label).await?;
                if v["failed"].as_object().is_some_and(|f| !f.is_empty()) {
                    return Err(invalid(format!("Zotero refused the item: {}", v["failed"])));
                }
                let key = v["successful"]["0"]["key"].as_str();
                Ok(SaveResult {
                    view_url: key.map(|k| format!("https://www.zotero.org/users/{user}/items/{k}")),
                    ..done("Saved to")
                })
            }
            "eagle" => {
                let base = s
                    .get("url")
                    .unwrap_or_else(|| "http://localhost:41595".into());
                let items: Vec<Value> = info
                    .entry
                    .media
                    .iter()
                    .map(|m| json!({ "url": m.url, "name": info.title(), "website": info.url(), "annotation": info.placeholder("feed_title") }))
                    .collect();
                if items.is_empty() {
                    return Err(invalid("this entry has no images or videos"));
                }
                let n = items.len();
                ok_json(
                    send(
                        client
                            .post(format!(
                                "{}/api/item/addFromURLs",
                                base.trim_end_matches('/')
                            ))
                            .json(&json!({ "items": items })),
                    )
                    .await?,
                    spec.label,
                )
                .await?;
                Ok(SaveResult {
                    message: format!("Sent {n} item{} to Eagle", if n == 1 { "" } else { "s" }),
                    ..Default::default()
                })
            }
            "qbittorrent" => {
                let links = torrents(&info.entry);
                if links.is_empty() {
                    return Err(invalid("this entry has no torrent or magnet links"));
                }
                let base = s.base("url")?;
                let login = send(
                    client
                        .post(format!("{base}/api/v2/auth/login"))
                        .header(header::REFERER, &base)
                        .form(&[
                            ("username", s.get("username").unwrap_or_default()),
                            ("password", s.get("password").unwrap_or_default()),
                        ]),
                )
                .await?;
                let cookie = login
                    .headers()
                    .get(header::SET_COOKIE)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|c| c.split(';').next())
                    .map(String::from);
                let body = crate::net::text_limited(login, crate::net::BODY_LIMIT)
                    .await
                    .unwrap_or_default();
                if !body.trim().eq_ignore_ascii_case("ok.") && cookie.is_none() {
                    return Err(invalid("qBittorrent refused the username or password"));
                }
                let mut r = client
                    .post(format!("{base}/api/v2/torrents/add"))
                    .header(header::REFERER, &base)
                    .form(&[("urls", links.join("\n"))]);
                if let Some(c) = cookie {
                    r = r.header(header::COOKIE, c);
                }
                let resp = send(r).await?;
                if !resp.status().is_success() {
                    return Err(invalid(format!("qBittorrent answered {}", resp.status())));
                }
                Ok(SaveResult {
                    message: format!(
                        "Sent {} download{} to qBittorrent",
                        links.len(),
                        if links.len() == 1 { "" } else { "s" }
                    ),
                    ..Default::default()
                })
            }
            "transmission" => {
                let links = torrents(&info.entry);
                if links.is_empty() {
                    return Err(invalid("this entry has no torrent or magnet links"));
                }
                let rpc = s.need("url", "RPC address")?;
                let auth = |r: reqwest::RequestBuilder| match s.get("username") {
                    Some(u) => r.basic_auth(u, s.get("password")),
                    None => r,
                };
                let mut session = String::new();
                for link in &links {
                    for _ in 0..2 {
                        let resp = send(auth(client.post(&rpc)).header("X-Transmission-Session-Id", &session)
                            .json(&json!({ "method": "torrent-add", "arguments": { "filename": link } }))).await?;
                        if resp.status().as_u16() == 409 {
                            // First call: Transmission hands out the session id.
                            session = resp
                                .headers()
                                .get("X-Transmission-Session-Id")
                                .and_then(|v| v.to_str().ok())
                                .unwrap_or_default()
                                .to_string();
                            continue;
                        }
                        let v = ok_json(resp, spec.label).await?;
                        if v["result"].as_str() != Some("success") {
                            return Err(invalid(format!(
                                "Transmission: {}",
                                v["result"].as_str().unwrap_or("failed")
                            )));
                        }
                        break;
                    }
                }
                Ok(SaveResult {
                    message: format!(
                        "Sent {} download{} to Transmission",
                        links.len(),
                        if links.len() == 1 { "" } else { "s" }
                    ),
                    ..Default::default()
                })
            }
            other => Err(invalid(format!("unknown integration “{other}”"))),
        }
    }

    /// Notion databases the integration can see (for the picker).
    pub async fn notion_databases(
        &self,
        uid: i64,
        token: Option<String>,
    ) -> EngineResult<Vec<(String, String)>> {
        let token = match token.filter(|t| !t.is_empty()) {
            Some(t) => t,
            None => self
                .integration_settings(uid, "notion")
                .await?
                .1
                .need("token", "integration secret")?,
        };
        let (_, client) = self.media_client().await?;
        let v = ok_json(
            client.post("https://api.notion.com/v1/search").bearer_auth(token).header("Notion-Version", "2022-06-28")
                .json(&json!({ "filter": { "property": "object", "value": "database" }, "page_size": 100 }))
                .timeout(TIMEOUT).send().await.map_err(|e| invalid(format!("couldn't reach Notion: {e}")))?,
            "Notion",
        )
        .await?;
        Ok(v["results"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|d| {
                        let id = d["id"].as_str()?.to_string();
                        let title = d["title"]
                            .as_array()
                            .map(|t| {
                                t.iter()
                                    .filter_map(|x| x["plain_text"].as_str())
                                    .collect::<String>()
                            })
                            .unwrap_or_default();
                        Some((
                            id,
                            if title.is_empty() {
                                "Untitled database".into()
                            } else {
                                title
                            },
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    /// A Notion database's properties: (name, type).
    pub async fn notion_properties(
        &self,
        uid: i64,
        database_id: &str,
    ) -> EngineResult<Vec<(String, String)>> {
        let token = self
            .integration_settings(uid, "notion")
            .await?
            .1
            .need("token", "integration secret")?;
        let (_, client) = self.media_client().await?;
        let v = ok_json(
            client
                .get(format!(
                    "https://api.notion.com/v1/databases/{}",
                    lumen_types::encode_component(database_id)
                ))
                .bearer_auth(token)
                .header("Notion-Version", "2022-06-28")
                .timeout(TIMEOUT)
                .send()
                .await
                .map_err(|e| invalid(format!("couldn't reach Notion: {e}")))?,
            "Notion",
        )
        .await?;
        Ok(v["properties"]
            .as_object()
            .map(|o| {
                o.iter()
                    .map(|(k, p)| (k.clone(), p["type"].as_str().unwrap_or("").to_string()))
                    .collect()
            })
            .unwrap_or_default())
    }

    // ── Custom integrations ─────────────────────────────────────────────────

    pub fn validate_custom(c: &CustomIntegrationInput) -> EngineResult<()> {
        if c.name.trim().is_empty() {
            return Err(invalid("give the integration a name"));
        }
        let url = c.template.url.trim();
        if url.is_empty() {
            return Err(invalid("the URL template is empty"));
        }
        match c.kind {
            CustomKind::Http => {
                let method = if c.template.method.is_empty() {
                    "POST".into()
                } else {
                    c.template.method.to_uppercase()
                };
                if !["GET", "POST", "PUT", "PATCH", "DELETE"].contains(&method.as_str()) {
                    return Err(invalid(
                        "the method must be GET, POST, PUT, PATCH or DELETE",
                    ));
                }
                if !(url.starts_with("http://") || url.starts_with("https://")) {
                    return Err(invalid(
                        "an HTTP integration's URL must start with http:// or https://",
                    ));
                }
            }
            CustomKind::UrlScheme => {
                if app_scheme(url).is_none() {
                    return Err(invalid(
                        "use an app URL scheme like obsidian://, things:// or bear://",
                    ));
                }
            }
        }
        Ok(())
    }

    /// Preview a custom integration (saved or not) against an entry.
    pub async fn preview_custom(
        &self,
        uid: i64,
        c: &CustomIntegrationInput,
        entry_id: i64,
        selection: Option<String>,
    ) -> EngineResult<RenderedRequest> {
        let info = self.entry_info(uid, entry_id, selection).await?;
        Ok(render_custom(&custom_from_input(c), &info))
    }

    /// Run a custom integration: send the HTTP request, or return the URL to open.
    pub async fn run_custom(
        &self,
        uid: i64,
        id: i64,
        entry_id: i64,
        selection: Option<String>,
    ) -> EngineResult<SaveResult> {
        self.db().owns("custom_integrations", id, uid).await?;
        let c = self.db().custom_integration(id).await?;
        if !c.enabled {
            return Err(invalid(format!("“{}” is turned off", c.name)));
        }
        let info = self.entry_info(uid, entry_id, selection).await?;
        let r = render_custom(&c, &info);
        if c.kind == CustomKind::UrlScheme {
            // The filled-in URL must still start with the template's scheme.
            if app_scheme(&r.url) != app_scheme(c.template.url.trim()) {
                return Err(invalid(
                    "that link doesn't use the integration's app scheme",
                ));
            }
            return Ok(SaveResult {
                message: format!("Opening {}", c.name),
                open_url: Some(r.url),
                ..Default::default()
            });
        }
        let (_, client) = self.media_client().await?;
        let method = Method::from_bytes(r.method.as_bytes()).map_err(|_| invalid("bad method"))?;
        let mut req = client.request(method, &r.url).timeout(TIMEOUT);
        for (k, v) in &r.headers {
            req = req.header(k.as_str(), v.as_str());
        }
        if !r.body.is_empty() {
            let json_like = r.body.trim_start().starts_with(['{', '[']);
            if json_like
                && !r
                    .headers
                    .iter()
                    .any(|(k, _)| k.eq_ignore_ascii_case("content-type"))
            {
                req = req.header(header::CONTENT_TYPE, "application/json");
            }
            req = req.body(r.body.clone());
        }
        let resp = req
            .send()
            .await
            .map_err(|e| invalid(format!("couldn't reach {}: {e}", c.name)))?;
        let status = resp.status();
        if !status.is_success() {
            let text = crate::net::text_limited(resp, crate::net::BODY_LIMIT)
                .await
                .unwrap_or_default();
            return Err(invalid(format!(
                "{} answered {status}: {}",
                c.name,
                text.chars().take(160).collect::<String>()
            )));
        }
        Ok(SaveResult {
            message: format!("Sent to {}", c.name),
            ..Default::default()
        })
    }

    // ── Export / import ─────────────────────────────────────────────────────

    pub async fn export_integrations(
        &self,
        uid: i64,
        include_secrets: bool,
    ) -> EngineResult<IntegrationsExport> {
        let mut integrations = BTreeMap::new();
        for spec in INTEGRATIONS {
            let (enabled, s) = self.integration_settings(uid, spec.kind).await?;
            if !enabled && s.config.is_empty() && s.secrets.is_empty() {
                continue;
            }
            integrations.insert(
                spec.kind.to_string(),
                IntegrationInput {
                    enabled,
                    config: s.config,
                    secrets: if include_secrets {
                        s.secrets
                    } else {
                        BTreeMap::new()
                    },
                },
            );
        }
        let custom = self
            .db()
            .custom_integrations(uid)
            .await?
            .into_iter()
            .map(|c| CustomIntegrationInput {
                name: c.name,
                icon: c.icon,
                kind: c.kind,
                template: c.template,
                enabled: c.enabled,
            })
            .collect();
        Ok(IntegrationsExport {
            version: 1,
            integrations,
            custom,
        })
    }

    /// Import settings: built-in ones are replaced (secrets kept when the
    /// file has none), custom integrations are added.
    pub async fn import_integrations(
        &self,
        uid: i64,
        x: &IntegrationsExport,
    ) -> EngineResult<(usize, usize)> {
        for c in &x.custom {
            Self::validate_custom(c)?;
        }
        let mut n = 0;
        for (kind, input) in &x.integrations {
            if integration_spec(kind).is_none() {
                continue;
            }
            // A file without secrets keeps the stored ones; don't fail on
            // "needs a token" for an otherwise valid import.
            let mut input = input.clone();
            let saved = self.save_integration(uid, kind, &input).await;
            if saved.is_err() {
                input.enabled = false;
                self.save_integration(uid, kind, &input).await?;
            }
            n += 1;
        }
        for c in &x.custom {
            self.db().create_custom_integration(uid, c).await?;
        }
        Ok((n, x.custom.len()))
    }
}

fn custom_from_input(c: &CustomIntegrationInput) -> CustomIntegration {
    CustomIntegration {
        id: 0,
        name: c.name.clone(),
        icon: c.icon.clone(),
        kind: c.kind,
        template: c.template.clone(),
        enabled: c.enabled,
        created_at: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumen_db::integrations::CustomTemplate;

    fn info() -> EntryInfo {
        EntryInfo {
            entry: Entry {
                id: 7,
                feed_id: None,
                inbox_id: None,
                guid: "g".into(),
                url: Some("https://blog.test/a b?x=1&y=2".into()),
                title: Some("Hello \"world\"".into()),
                author: Some("Ana".into()),
                author_url: None,
                author_avatar: None,
                language: None,
                description: Some("short".into()),
                content_html: Some(
                    "<p>Body <a href=\"magnet:?xt=urn:btih:abc&amp;dn=x\">dl</a></p>".into(),
                ),
                content_readable: None,
                published_at: Some(1_700_000_000_000),
                inserted_at: 0,
                media: vec![],
                attachments: vec![],
                categories: vec!["rust".into(), "web".into()],
                extra_links: vec![],
                read_at: None,
                starred_at: None,
                read_later_at: None,
                hidden: false,
                ai_summary: None,
                extracted_at: None,
                open_mode: None,
                play_position: None,
                play_completed_at: None,
            },
            feed: None,
            folder_path: "Tech/Rust".into(),
            markdown: "Body [dl](magnet:?xt)".into(),
            selection: None,
        }
    }

    #[test]
    fn placeholders_are_escaped_for_their_place() {
        let i = info();
        assert_eq!(
            render("https://x.test/?u=[url]", &i, Escape::Url),
            "https://x.test/?u=https%3A%2F%2Fblog.test%2Fa%20b%3Fx%3D1%26y%3D2"
        );
        assert_eq!(
            render(r#"{"t":"[title]","tags":"[tags]"}"#, &i, Escape::Json),
            r#"{"t":"Hello \"world\"","tags":"rust, web"}"#
        );
        assert_eq!(
            render("[folder_path] [unknown] [entry_id]", &i, Escape::Raw),
            "Tech/Rust [unknown] 7"
        );
        let c = CustomIntegration {
            id: 1,
            name: "x".into(),
            icon: None,
            kind: CustomKind::Http,
            enabled: true,
            created_at: 0,
            template: CustomTemplate {
                method: "post".into(),
                url: "https://h.test/save?title=[title]".into(),
                headers: vec![
                    ("Authorization".into(), "Bearer abc".into()),
                    ("".into(), "skip".into()),
                ],
                body: r#"{"url":"[url]","md":"[content_markdown]"}"#.into(),
            },
        };
        let r = render_custom(&c, &i);
        assert_eq!(r.method, "POST");
        assert!(r.url.ends_with("title=Hello%20%22world%22"));
        assert_eq!(r.headers.len(), 1);
        let body: Value = serde_json::from_str(&r.body).unwrap();
        assert_eq!(body["url"], "https://blog.test/a b?x=1&y=2");
    }

    #[test]
    fn finds_torrents() {
        assert_eq!(
            torrents(&info().entry),
            vec!["magnet:?xt=urn:btih:abc&dn=x".to_string()]
        );
    }

    #[test]
    fn app_schemes() {
        assert_eq!(
            super::app_scheme("obsidian://new?x=1").as_deref(),
            Some("obsidian")
        );
        for bad in [
            "java\tscript:alert(1)",
            "[title]:x",
            "javascript:alert(1)",
            "JavaScript:x",
            " data:x",
            "file:///etc",
            "nocolon",
        ] {
            assert!(super::app_scheme(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn custom_validation() {
        let mk = |kind, url: &str, method: &str| CustomIntegrationInput {
            name: "x".into(),
            icon: None,
            kind,
            enabled: true,
            template: CustomTemplate {
                method: method.into(),
                url: url.into(),
                ..Default::default()
            },
        };
        assert!(Engine::validate_custom(&mk(CustomKind::Http, "https://a.test", "PUT")).is_ok());
        assert!(Engine::validate_custom(&mk(CustomKind::Http, "ftp://a.test", "POST")).is_err());
        assert!(Engine::validate_custom(&mk(CustomKind::Http, "https://a.test", "TRACE")).is_err());
        assert!(
            Engine::validate_custom(&mk(
                CustomKind::UrlScheme,
                "things:///add?title=[title]",
                ""
            ))
            .is_ok()
        );
        assert!(
            Engine::validate_custom(&mk(CustomKind::UrlScheme, "javascript:alert(1)", "")).is_err()
        );
    }
}
