//! One function per command. Each writes to `out` so tests can capture it.

use std::{collections::HashMap, io::Write, path::Path};

use anyhow::{Context, Result};
use lumen_types::{
    Entry, EntryPage, EntryQuery, Feed, FeedList, FeedWithCount, Filter, FolderNode, ImportReport,
    IssuedToken, SearchHit, Tree, User, ViewType, encode_component,
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::{
    cli::MarkAction,
    client::{ApiError, Client},
    config::{self, StoredConfig},
    output::{date, html_to_text, one_line, strip_tags, table, truncate},
};

/// A signed-in (or not) client plus the output mode.
pub struct App {
    pub client: Client,
    pub json: bool,
}

fn parse<T: DeserializeOwned>(v: &Value) -> Result<T> {
    T::deserialize(v).context("unexpected response from the server (is the CLI up to date?)")
}

fn print_json(out: &mut dyn Write, v: &Value) -> Result<()> {
    if !v.is_null() {
        writeln!(out, "{}", serde_json::to_string_pretty(v)?)?;
    }
    Ok(())
}

fn plural(n: impl Into<i64>, one: &str, many: &str) -> String {
    let n = n.into();
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Sign in for an API token and store it at `path` (when given).
pub async fn login(
    server: &str,
    email: &str,
    password: &str,
    path: Option<&Path>,
    json: bool,
    out: &mut dyn Write,
) -> Result<StoredConfig> {
    let client = Client::new(server, None)?;
    let name = match config::process_env("HOSTNAME").or_else(|| config::process_env("COMPUTERNAME"))
    {
        Some(h) if !h.trim().is_empty() => format!("lumen CLI on {}", h.trim()),
        _ => "lumen CLI".to_string(),
    };
    let v = client
        .post(
            "/api/auth/token",
            &json!({"email": email, "password": password, "name": name}),
        )
        .await?;
    let issued: IssuedToken = parse(&v)?;
    let cfg = StoredConfig {
        server: client.server().to_string(),
        token: issued.token,
    };
    if let Some(p) = path {
        config::save(p, &cfg)?;
    }
    if json {
        // Never echo the token itself.
        print_json(out, &json!({"server": cfg.server, "user": v["user"]}))?;
    } else {
        writeln!(
            out,
            "Signed in to {} as {} <{}>.",
            cfg.server, issued.user.name, issued.user.email
        )?;
        match path {
            Some(p) => writeln!(out, "Token saved to {}", p.display())?,
            None => writeln!(
                out,
                "No config directory found; the token was not saved (set LUMEN_CONFIG)."
            )?,
        }
    }
    Ok(cfg)
}

/// Revoke the stored token on its server and delete the config file.
pub async fn logout(path: Option<&Path>, out: &mut dyn Write) -> Result<()> {
    let Some(path) = path else {
        writeln!(out, "Not signed in.")?;
        return Ok(());
    };
    let stored = match config::load(path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("warning: {e:#}");
            None
        }
    };
    if let Some(s) = &stored {
        let revoke = async {
            Client::new(&s.server, Some(s.token.clone()))?
                .post("/api/auth/logout", &json!({}))
                .await
        };
        if let Err(e) = revoke.await {
            eprintln!("warning: could not revoke the token on the server: {e:#}");
        }
    }
    let removed = config::delete(path)?;
    match (&stored, removed) {
        (Some(s), _) => writeln!(out, "Signed out of {}.", s.server)?,
        (None, true) => writeln!(out, "Removed {}.", path.display())?,
        (None, false) => writeln!(out, "Not signed in.")?,
    }
    Ok(())
}

/// Each feed with its folder path ("Tech/Rust #3") or `None` at the top level.
fn flatten_tree(tree: &Tree) -> Vec<(Option<String>, &FeedWithCount)> {
    fn walk<'a>(
        node: &'a FolderNode,
        prefix: &str,
        acc: &mut Vec<(Option<String>, &'a FeedWithCount)>,
    ) {
        let path = if prefix.is_empty() {
            node.folder.name.clone()
        } else {
            format!("{prefix}/{}", node.folder.name)
        };
        let label = format!("{path} #{}", node.folder.id);
        for f in &node.feeds {
            acc.push((Some(label.clone()), f));
        }
        for child in &node.children {
            walk(child, &path, acc);
        }
    }
    let mut acc: Vec<_> = tree.feeds.iter().map(|f| (None, f)).collect();
    for node in &tree.folders {
        walk(node, "", &mut acc);
    }
    acc
}

pub fn feeds_table(tree: &Tree) -> String {
    let rows: Vec<Vec<String>> = flatten_tree(tree)
        .into_iter()
        .map(|(folder, f)| {
            let feed = &f.feed;
            let mut title = truncate(&one_line(feed.display_title()), 50);
            if feed.paused {
                title.push_str(" [paused]");
            } else if feed.last_error.is_some() {
                title.push_str(" [error]");
            }
            vec![
                feed.id.to_string(),
                f.unread.to_string(),
                feed.view_type.as_str().to_string(),
                folder.unwrap_or_else(|| "-".into()),
                title,
                feed.url.clone(),
            ]
        })
        .collect();
    table(&["ID", "UNREAD", "VIEW", "FOLDER", "TITLE", "URL"], &rows)
}

pub fn entries_table(page: &EntryPage, feeds: &HashMap<i64, String>) -> String {
    let rows: Vec<Vec<String>> = page
        .entries
        .iter()
        .map(|e| {
            let mut flags = String::new();
            flags.push(if e.read_at.is_none() { '•' } else { ' ' });
            flags.push(if e.starred_at.is_some() { '★' } else { ' ' });
            let feed = e
                .feed_id
                .and_then(|id| feeds.get(&id))
                .map(|t| truncate(&one_line(t), 24))
                .unwrap_or_else(|| "-".into());
            let title = e.title.as_deref().map(one_line).unwrap_or_default();
            let title = if title.is_empty() {
                e.description
                    .as_deref()
                    .map(|d| one_line(&strip_tags(d)))
                    .unwrap_or_else(|| "(untitled)".into())
            } else {
                title
            };
            vec![
                e.id.to_string(),
                flags,
                date(e.published_at.or(Some(e.inserted_at))),
                feed,
                truncate(&title, 80),
            ]
        })
        .collect();
    table(&["ID", "", "DATE", "FEED", "TITLE"], &rows)
}

pub fn search_table(hits: &[SearchHit]) -> String {
    let rows: Vec<Vec<String>> = hits
        .iter()
        .map(|h| {
            vec![
                h.entry.id.to_string(),
                date(h.entry.published_at.or(Some(h.entry.inserted_at))),
                truncate(&one_line(h.entry.title.as_deref().unwrap_or("")), 60),
                truncate(&one_line(&strip_tags(&h.snippet)), 60),
            ]
        })
        .collect();
    table(&["ID", "DATE", "TITLE", "MATCH"], &rows)
}

pub fn lists_table(lists: &[FeedList]) -> String {
    let rows: Vec<Vec<String>> = lists
        .iter()
        .map(|l| {
            vec![
                l.id.to_string(),
                l.unread.to_string(),
                l.feed_ids.len().to_string(),
                l.view_type.as_str().to_string(),
                truncate(&one_line(&l.title), 50),
                match (&l.slug, l.is_public) {
                    (Some(slug), true) => format!("/public/lists/{slug}"),
                    _ => "-".into(),
                },
            ]
        })
        .collect();
    table(&["ID", "UNREAD", "FEEDS", "VIEW", "TITLE", "PUBLIC"], &rows)
}

/// Entry header and body as plain text.
pub fn render_entry(e: &Entry, feed_title: Option<&str>) -> String {
    let mut s = String::new();
    s.push_str(
        e.title
            .as_deref()
            .map(one_line)
            .as_deref()
            .unwrap_or("(untitled)"),
    );
    s.push('\n');
    if let Some(url) = &e.url {
        s.push_str(url);
        s.push('\n');
    }
    let mut meta: Vec<String> = vec![];
    if let Some(f) = feed_title {
        meta.push(one_line(f));
    }
    if let Some(a) = e.author.as_deref().filter(|a| !a.trim().is_empty()) {
        meta.push(one_line(a));
    }
    meta.push(date(e.published_at.or(Some(e.inserted_at))));
    if e.read_at.is_none() {
        meta.push("unread".into());
    }
    if e.starred_at.is_some() {
        meta.push("starred".into());
    }
    s.push_str(&meta.join(" · "));
    s.push_str("\n\n");
    let html = e
        .content_readable
        .as_deref()
        .or(e.content_html.as_deref())
        .or(e.description.as_deref())
        .unwrap_or("");
    let body = html_to_text(html);
    s.push_str(if body.is_empty() {
        "(no content)"
    } else {
        &body
    });
    s.push('\n');
    if !e.attachments.is_empty() {
        s.push_str("\nAttachments:\n");
        for a in &e.attachments {
            s.push_str("  ");
            s.push_str(&a.url);
            s.push('\n');
        }
    }
    s
}

impl App {
    pub async fn status(&self, out: &mut dyn Write) -> Result<()> {
        let health = self.client.get("/api/health").await?;
        let (user, unread) = if self.client.has_token() {
            match self.client.get("/api/account").await {
                Ok(u) => {
                    let tree = self.client.get("/api/tree").await?;
                    (u, tree["total_unread"].clone())
                }
                Err(e)
                    if e.downcast_ref::<ApiError>()
                        .is_some_and(|e| e.status == 401) =>
                {
                    (Value::Null, Value::Null)
                }
                Err(e) => return Err(e),
            }
        } else {
            (Value::Null, Value::Null)
        };
        if self.json {
            return print_json(
                out,
                &json!({
                    "server": self.client.server(),
                    "version": health["version"],
                    "user": user,
                    "total_unread": unread,
                }),
            );
        }
        writeln!(out, "Server:  {}", self.client.server())?;
        writeln!(
            out,
            "Version: {}",
            health["version"].as_str().unwrap_or("?")
        )?;
        if user.is_null() {
            writeln!(out, "User:    not signed in (run `lumen login`)")?;
        } else {
            let u: User = parse(&user)?;
            let admin = if u.admin { " (admin)" } else { "" };
            writeln!(out, "User:    {} <{}>{admin}", u.name, u.email)?;
            writeln!(out, "Unread:  {}", unread.as_i64().unwrap_or(0))?;
        }
        Ok(())
    }

    pub async fn feeds(&self, out: &mut dyn Write) -> Result<()> {
        let v = self.client.get("/api/tree").await?;
        if self.json {
            return print_json(out, &v);
        }
        let tree: Tree = parse(&v)?;
        if tree.feeds.is_empty() && tree.folders.iter().all(|f| f.feeds.is_empty()) {
            writeln!(
                out,
                "No subscriptions yet. Add one with `lumen subscribe <url>`."
            )?;
            return Ok(());
        }
        write!(out, "{}", feeds_table(&tree))?;
        writeln!(out, "\n{} unread", tree.total_unread)?;
        Ok(())
    }

    pub async fn subscribe(
        &self,
        url: &str,
        folder: Option<i64>,
        view: Option<ViewType>,
        title: Option<&str>,
        out: &mut dyn Write,
    ) -> Result<Feed> {
        let v = self
            .client
            .post(
                "/api/feeds",
                &json!({"url": url, "folder_id": folder, "view_type": view, "title": title}),
            )
            .await?;
        let feed: Feed = parse(&v)?;
        if self.json {
            print_json(out, &v)?;
        } else {
            writeln!(
                out,
                "Subscribed to {} (feed #{}).",
                one_line(feed.display_title()),
                feed.id
            )?;
        }
        Ok(feed)
    }

    pub async fn unsubscribe(&self, feed_id: i64, out: &mut dyn Write) -> Result<()> {
        let v = self.client.delete(&format!("/api/feeds/{feed_id}")).await?;
        if self.json {
            return print_json(out, &v);
        }
        writeln!(out, "Unsubscribed from feed #{feed_id}.")?;
        Ok(())
    }

    pub async fn refresh(
        &self,
        feed: Option<i64>,
        folder: Option<i64>,
        out: &mut dyn Write,
    ) -> Result<()> {
        let body = match (feed, folder) {
            (Some(id), _) => json!({"feed_id": id, "wait": true}),
            (None, Some(id)) => json!({"folder_id": id}),
            (None, None) => json!({}),
        };
        let v = self.client.post("/api/refresh", &body).await?;
        if self.json {
            return print_json(out, &v);
        }
        let report = &v["report"];
        if report.is_object() {
            let id = report["feed_id"].as_i64().unwrap_or_default();
            if let Some(err) = report["error"].as_str() {
                writeln!(out, "Feed #{id} failed: {err}")?;
            } else if report["not_modified"].as_bool() == Some(true) {
                writeln!(out, "Feed #{id}: not modified.")?;
            } else {
                let n = report["new_entries"].as_i64().unwrap_or(0);
                writeln!(
                    out,
                    "Feed #{id}: {}.",
                    plural(n, "new entry", "new entries")
                )?;
            }
        } else {
            let n = v["queued"].as_i64().unwrap_or(0);
            writeln!(out, "Queued {} for refresh.", plural(n, "feed", "feeds"))?;
        }
        Ok(())
    }

    pub async fn entries(&self, q: &EntryQuery, out: &mut dyn Write) -> Result<EntryPage> {
        let v = self
            .client
            .get(&format!("/api/entries?{}", q.to_query_string()))
            .await?;
        let page: EntryPage = parse(&v)?;
        if self.json {
            print_json(out, &v)?;
            return Ok(page);
        }
        if page.entries.is_empty() {
            writeln!(out, "No entries.")?;
            return Ok(page);
        }
        let feeds: Vec<Feed> = parse(&self.client.get("/api/feeds").await?)?;
        let titles: HashMap<i64, String> = feeds
            .iter()
            .map(|f| (f.id, f.display_title().to_string()))
            .collect();
        write!(out, "{}", entries_table(&page, &titles))?;
        if let Some(c) = &page.next_cursor {
            writeln!(out, "\nMore: add --cursor {c}")?;
        }
        Ok(page)
    }

    pub async fn read(&self, id: i64, full: bool, out: &mut dyn Write) -> Result<()> {
        let v = if full {
            self.client
                .post(&format!("/api/entries/{id}/full-text"), &json!({}))
                .await?
        } else {
            self.client.get(&format!("/api/entries/{id}")).await?
        };
        if self.json {
            return print_json(out, &v);
        }
        let e: Entry = parse(&v)?;
        let feed_title = match e.feed_id {
            Some(fid) => self
                .client
                .get(&format!("/api/feeds/{fid}"))
                .await
                .ok()
                .and_then(|f| parse::<Feed>(&f).ok())
                .map(|f| f.display_title().to_string()),
            None => None,
        };
        write!(out, "{}", render_entry(&e, feed_title.as_deref()))?;
        Ok(())
    }

    pub async fn mark(&self, action: MarkAction, ids: &[i64], out: &mut dyn Write) -> Result<u64> {
        let (field, value) = action.field();
        let mut body = json!({"ids": ids});
        body[field] = json!(value);
        let v = self.client.post("/api/entries/state", &body).await?;
        let n = v["affected"].as_u64().unwrap_or(0);
        if self.json {
            print_json(out, &v)?;
        } else {
            writeln!(
                out,
                "Marked {} as {}.",
                plural(n as i64, "entry", "entries"),
                action.past_tense()
            )?;
        }
        Ok(n)
    }

    pub async fn search(&self, query: &str, limit: Option<i64>, out: &mut dyn Write) -> Result<()> {
        let mut path = format!("/api/search?q={}", encode_component(query));
        if let Some(l) = limit {
            path.push_str(&format!("&limit={l}"));
        }
        let v = self.client.get(&path).await?;
        if self.json {
            return print_json(out, &v);
        }
        let hits: Vec<SearchHit> = parse(&v)?;
        if hits.is_empty() {
            writeln!(out, "No matches.")?;
        } else {
            write!(out, "{}", search_table(&hits))?;
        }
        Ok(())
    }

    pub async fn lists(&self, out: &mut dyn Write) -> Result<()> {
        let v = self.client.get("/api/lists").await?;
        if self.json {
            return print_json(out, &v);
        }
        let lists: Vec<FeedList> = parse(&v)?;
        if lists.is_empty() {
            writeln!(out, "No lists.")?;
        } else {
            write!(out, "{}", lists_table(&lists))?;
        }
        Ok(())
    }

    pub async fn opml_export(&self, file: Option<&Path>, out: &mut dyn Write) -> Result<()> {
        let opml = self.client.get_text("/api/opml").await?;
        match file {
            Some(p) => {
                std::fs::write(p, &opml)
                    .with_context(|| format!("could not write {}", p.display()))?;
                if !self.json {
                    writeln!(out, "Exported subscriptions to {}.", p.display())?;
                }
            }
            None => {
                out.write_all(opml.as_bytes())?;
                if !opml.ends_with('\n') {
                    writeln!(out)?;
                }
            }
        }
        Ok(())
    }

    pub async fn opml_import(
        &self,
        file: &Path,
        folder: Option<i64>,
        out: &mut dyn Write,
    ) -> Result<ImportReport> {
        let body = std::fs::read_to_string(file)
            .with_context(|| format!("could not read {}", file.display()))?;
        let path = match folder {
            Some(id) => format!("/api/opml?folder_id={id}"),
            None => "/api/opml".to_string(),
        };
        let v = self
            .client
            .post_raw(&path, "text/x-opml; charset=utf-8", body)
            .await?;
        let report: ImportReport = parse(&v)?;
        if self.json {
            print_json(out, &v)?;
        } else {
            writeln!(
                out,
                "Imported {}; {} already followed; {} created.",
                plural(report.feeds_added as i64, "feed", "feeds"),
                report.feeds_skipped,
                plural(report.folders_created as i64, "folder", "folders"),
            )?;
        }
        Ok(report)
    }
}

/// The query for `lumen entries`.
#[allow(clippy::too_many_arguments)]
pub fn entry_query(
    feed: Option<i64>,
    folder: Option<i64>,
    list: Option<i64>,
    view: Option<ViewType>,
    unread: bool,
    starred: bool,
    limit: i64,
    cursor: Option<String>,
) -> EntryQuery {
    EntryQuery {
        feed_id: feed,
        folder_id: folder,
        list_id: list,
        view,
        filter: if unread {
            Filter::Unread
        } else if starred {
            Filter::Starred
        } else {
            Filter::All
        },
        limit: Some(limit.clamp(1, 500)),
        cursor,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumen_types::EntrySummary;

    fn feed(id: i64, title: &str, folder_id: Option<i64>) -> Feed {
        serde_json::from_value(json!({
            "id": id, "url": format!("https://f{id}.test/rss"), "site_url": null,
            "title": title, "custom_title": null, "description": null, "image": null,
            "language": null, "folder_id": folder_id, "sort_order": 0.0, "view_type": "articles",
            "ttl": null, "refresh_interval_override": null, "next_check_at": 0, "error_count": 0,
            "last_error": null, "error_since": null, "last_checked_at": null, "last_success_at": null,
            "is_rsshub": false, "rsshub_route": null, "websub_hub": null, "paused": false,
            "settings": {}, "created_at": 0, "unsubscribed_at": null, "previous_url": null
        }))
        .expect("feed fixture matches lumen-types")
    }

    fn summary(id: i64, title: Option<&str>, read: bool, starred: bool) -> EntrySummary {
        serde_json::from_value(json!({
            "id": id, "feed_id": 1, "inbox_id": null, "url": null, "title": title,
            "author": null, "author_avatar": null, "description": "<p>desc</p>",
            "published_at": null, "inserted_at": 0, "media": [], "attachments": [],
            "read_at": if read { Some(1) } else { None }, "starred_at": if starred { Some(1) } else { None },
            "read_later_at": null
        }))
        .expect("entry fixture matches lumen-types")
    }

    #[test]
    fn feeds_table_shows_folder_paths() {
        let tree: Tree = serde_json::from_value(json!({
            "folders": [{
                "folder": {"id": 1, "parent_id": null, "name": "Tech", "icon": null, "color": null,
                           "sort_order": 0.0, "collapsed": false, "default_view": null,
                           "settings": {}, "created_at": 0},
                "unread": 3,
                "children": [{
                    "folder": {"id": 2, "parent_id": 1, "name": "Rust", "icon": null, "color": null,
                               "sort_order": 0.0, "collapsed": false, "default_view": null,
                               "settings": {}, "created_at": 0},
                    "unread": 3, "children": [],
                    "feeds": [serde_json::to_value(FeedWithCount { feed: feed(7, "This Week in Rust", Some(2)), unread: 3 }).unwrap()]
                }],
                "feeds": []
            }],
            "feeds": [serde_json::to_value(FeedWithCount { feed: feed(9, "Loose", None), unread: 0 }).unwrap()],
            "total_unread": 3
        }))
        .unwrap();
        let t = feeds_table(&tree);
        let lines: Vec<&str> = t.lines().collect();
        assert_eq!(lines.len(), 3, "{t}");
        assert!(lines[0].starts_with("ID  UNREAD  VIEW      FOLDER"), "{t}");
        assert!(lines[1].starts_with("9   0       articles  -"), "{t}");
        assert!(lines[2].contains("Tech/Rust #2"), "{t}");
        assert!(lines[2].contains("This Week in Rust"), "{t}");
        assert!(lines[2].ends_with("https://f7.test/rss"), "{t}");
    }

    #[test]
    fn entries_table_flags_and_fallbacks() {
        let page = EntryPage {
            entries: vec![
                summary(1, Some("Hello\nworld"), false, true),
                summary(2, None, true, false),
            ],
            next_cursor: None,
        };
        let feeds = HashMap::from([(1, "My feed".to_string())]);
        let t = entries_table(&page, &feeds);
        let lines: Vec<&str> = t.lines().collect();
        assert!(lines[1].starts_with("1   •★  "), "{t}");
        assert!(lines[1].ends_with("My feed  Hello world"), "{t}");
        // Untitled entries show their description.
        assert!(lines[2].starts_with("2       "), "{t}");
        assert!(lines[2].ends_with("desc"), "{t}");
    }

    #[test]
    fn entry_renders_as_text() {
        let e: Entry = serde_json::from_value(json!({
            "id": 5, "feed_id": 1, "inbox_id": null, "guid": "g", "url": "https://s.test/5",
            "title": "A post", "author": "Ferris", "author_url": null, "author_avatar": null,
            "language": null, "description": null, "content_html": "<p>Hello <em>there</em></p>",
            "content_readable": null, "published_at": null, "inserted_at": 0, "media": [],
            "attachments": [], "categories": [], "extra_links": [], "read_at": null,
            "starred_at": 1, "read_later_at": null, "hidden": false, "ai_summary": null,
            "extracted_at": null
        }))
        .unwrap();
        let s = render_entry(&e, Some("Blog"));
        let lines: Vec<&str> = s.lines().collect();
        assert_eq!(lines[0], "A post");
        assert_eq!(lines[1], "https://s.test/5");
        assert!(lines[2].starts_with("Blog · Ferris · "), "{s}");
        assert!(lines[2].ends_with(" · unread · starred"), "{s}");
        assert_eq!(lines[3], "");
        assert_eq!(lines[4], "Hello *there*");
    }

    #[test]
    fn entry_query_maps_flags() {
        let q = entry_query(Some(3), None, None, None, true, false, 1000, None);
        assert_eq!(
            q.to_query_string(),
            "feed_id=3&filter=unread&sort=newest&limit=500"
        );
        let q = entry_query(
            None,
            None,
            None,
            Some(ViewType::Videos),
            false,
            true,
            5,
            None,
        );
        assert_eq!(
            q.to_query_string(),
            "view=videos&filter=starred&sort=newest&limit=5"
        );
    }

    #[test]
    fn plurals() {
        assert_eq!(plural(1, "entry", "entries"), "1 entry");
        assert_eq!(plural(0, "entry", "entries"), "0 entries");
    }
}
