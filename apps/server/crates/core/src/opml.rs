//! OPML import and export with nested folders preserved in both directions.
//!
//! [`parse`] reads a document into an [`OpmlDoc`] tree of folders and feeds;
//! [`export`] writes one back. The store builds the tree from its own folders
//! and feeds; nothing here knows about the database.

use std::{fmt::Write as _, time::Duration};

use quick_xml::{
    Reader,
    escape::escape,
    events::{BytesStart, Event},
};
use serde::{Deserialize, Serialize};

use crate::{fetch::Fetcher, parse::push_entity, rsshub, sanitize::collapse_ws, view::ViewType};

/// Most bytes read when downloading an OPML file.
pub const MAX_OPML_BYTES: usize = 5 * 1024 * 1024;

/// Deepest outline nesting accepted on import.
pub const MAX_DEPTH: usize = 64;

/// The title written when a document has none.
const DEFAULT_TITLE: &str = "Lumen subscriptions";

/// A parsed OPML outline tree.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct OpmlDoc {
    /// The document's `<head><title>`.
    pub title: Option<String>,
    /// Top-level folders and feeds, in document order.
    pub root: Vec<OpmlNode>,
}

/// A folder or a feed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum OpmlNode {
    /// An outline without a feed URL: a folder, possibly empty.
    Folder {
        /// The folder's name (`title`, else `text`, else "Untitled").
        name: String,
        /// Sub-folders and feeds, in document order.
        children: Vec<OpmlNode>,
    },
    /// An outline with an `xmlUrl`.
    Feed(OpmlFeed),
}

/// A feed outline.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct OpmlFeed {
    /// The feed address (`xmlUrl`); may be an `rsshub://` route.
    pub xml_url: String,
    /// The feed's name (`title`, else `text`).
    pub title: Option<String>,
    /// The site (`htmlUrl`).
    pub html_url: Option<String>,
    /// Lumen extension attribute (`lumen:view`), preserved on round-trip.
    pub view: Option<ViewType>,
}

/// How exported OPML is structured.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpmlLayout {
    /// Nested folders, as in Lumen.
    #[default]
    Folders,
    /// One top-level outline per view (Articles, Social, …).
    Views,
    /// No folders at all.
    Flat,
}

/// Why an OPML document couldn't be read or downloaded.
#[derive(Debug, Clone, thiserror::Error)]
pub enum OpmlError {
    /// The document isn't valid OPML.
    #[error("invalid OPML: {0}")]
    Invalid(String),
    /// The download failed.
    #[error("{0}")]
    Download(String),
}

impl OpmlDoc {
    /// How many feeds the tree holds, at any depth.
    pub fn feed_count(&self) -> usize {
        fn count(n: &[OpmlNode]) -> usize {
            n.iter()
                .map(|n| match n {
                    OpmlNode::Feed(_) => 1,
                    OpmlNode::Folder { children, .. } => count(children),
                })
                .sum()
        }
        count(&self.root)
    }

    /// Every feed, depth-first in document order.
    pub fn feeds(&self) -> Vec<&OpmlFeed> {
        fn walk<'a>(nodes: &'a [OpmlNode], out: &mut Vec<&'a OpmlFeed>) {
            for n in nodes {
                match n {
                    OpmlNode::Feed(f) => out.push(f),
                    OpmlNode::Folder { children, .. } => walk(children, out),
                }
            }
        }
        let mut out = vec![];
        walk(&self.root, &mut out);
        out
    }

    /// Rewrite `rsshub://` feed addresses to full URLs on `instance` (without
    /// its access key), for readers that don't understand the shorthand.
    pub fn resolve_rsshub_routes(&mut self, instance: &str) {
        fn walk(nodes: &mut [OpmlNode], instance: &str) {
            for n in nodes {
                match n {
                    OpmlNode::Feed(f) => {
                        if let Some(route) = rsshub::parse_shorthand(&f.xml_url) {
                            f.xml_url = rsshub::route_url(instance, &route);
                        }
                    }
                    OpmlNode::Folder { children, .. } => walk(children, instance),
                }
            }
        }
        walk(&mut self.root, instance);
    }

    /// The same feeds arranged by `layout`: unchanged ([`OpmlLayout::Folders`]),
    /// grouped into one folder per view ([`OpmlLayout::Views`], empty views
    /// left out), or with no folders ([`OpmlLayout::Flat`]).
    pub fn arranged(&self, layout: OpmlLayout) -> OpmlDoc {
        let root = match layout {
            OpmlLayout::Folders => self.root.clone(),
            OpmlLayout::Flat => self
                .feeds()
                .into_iter()
                .map(|f| OpmlNode::Feed(f.clone()))
                .collect(),
            OpmlLayout::Views => {
                let feeds = self.feeds();
                ViewType::ALL
                    .iter()
                    .filter_map(|v| {
                        let children: Vec<OpmlNode> = feeds
                            .iter()
                            .filter(|f| f.view.unwrap_or_default() == *v)
                            .map(|f| OpmlNode::Feed((*f).clone()))
                            .collect();
                        (!children.is_empty()).then(|| OpmlNode::Folder {
                            name: v.label().to_string(),
                            children,
                        })
                    })
                    .collect()
            }
        };
        OpmlDoc {
            title: self.title.clone(),
            root,
        }
    }
}

/// Parse an OPML document. Feed outlines nested inside feed outlines are
/// hoisted next to their parent; outlines without a feed URL are folders.
pub fn parse(input: &str) -> Result<OpmlDoc, OpmlError> {
    /// An open `<outline>`: a folder collecting children, or a feed whose
    /// (unusual) children are hoisted to the feed's own level on close.
    enum Frame {
        Folder(String, Vec<OpmlNode>),
        Feed(Vec<OpmlNode>),
    }
    fn push(stack: &mut [Frame], doc: &mut OpmlDoc, node: OpmlNode) {
        match stack.last_mut() {
            Some(Frame::Folder(_, c) | Frame::Feed(c)) => c.push(node),
            None => doc.root.push(node),
        }
    }

    // Text isn't trimmed: entity references split it into pieces, and
    // trimming each piece would eat the spaces around them.
    let mut reader = Reader::from_str(input);
    let mut doc = OpmlDoc::default();
    let mut stack: Vec<Frame> = vec![];
    let (mut in_body, mut in_title, mut saw_opml) = (false, false, false);
    let mut title = String::new();

    loop {
        match reader
            .read_event()
            .map_err(|e| OpmlError::Invalid(e.to_string()))?
        {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == "opml" => {
                saw_opml = true
            }
            Event::Start(e) if e.local_name().as_ref() == "body" => in_body = true,
            Event::End(e) if e.local_name().as_ref() == "body" => in_body = false,
            Event::Start(e) if e.local_name().as_ref() == "title" && !in_body => {
                in_title = true;
                title.clear();
            }
            Event::End(e) if e.local_name().as_ref() == "title" && in_title => {
                in_title = false;
                let t = collapse_ws(&title);
                doc.title = (!t.is_empty()).then_some(t);
            }
            Event::Text(t) if in_title => title.push_str(&t.xml10_content()),
            Event::CData(t) if in_title => title.push_str(t.as_ref()),
            Event::GeneralRef(r) if in_title => push_entity(&mut title, &r),
            Event::Start(e) if in_body && e.local_name().as_ref() == "outline" => {
                // The tree is walked recursively later; don't let a hostile
                // file nest deep enough to overflow the stack.
                if stack.len() >= MAX_DEPTH {
                    return Err(OpmlError::Invalid("outlines nested too deeply".into()));
                }
                let a = attrs(&e)?;
                match a.feed() {
                    Some(feed) => {
                        push(&mut stack, &mut doc, OpmlNode::Feed(feed));
                        stack.push(Frame::Feed(vec![]));
                    }
                    None => stack.push(Frame::Folder(
                        a.name().unwrap_or_else(|| "Untitled".into()),
                        vec![],
                    )),
                }
            }
            Event::Empty(e) if in_body && e.local_name().as_ref() == "outline" => {
                let a = attrs(&e)?;
                let node = match a.feed() {
                    Some(feed) => OpmlNode::Feed(feed),
                    // Empty folders are kept so structure survives round-trips.
                    None => OpmlNode::Folder {
                        name: a.name().unwrap_or_else(|| "Untitled".into()),
                        children: vec![],
                    },
                };
                push(&mut stack, &mut doc, node);
            }
            Event::End(e) if in_body && e.local_name().as_ref() == "outline" => {
                match stack
                    .pop()
                    .ok_or_else(|| OpmlError::Invalid("unbalanced outline".into()))?
                {
                    Frame::Folder(name, children) => {
                        push(&mut stack, &mut doc, OpmlNode::Folder { name, children })
                    }
                    Frame::Feed(children) => {
                        for c in children {
                            push(&mut stack, &mut doc, c);
                        }
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if !saw_opml {
        return Err(OpmlError::Invalid("missing <opml> root element".into()));
    }
    Ok(doc)
}

/// The `<outline>` attributes Lumen reads.
#[derive(Default)]
struct OutlineAttrs {
    text: Option<String>,
    title: Option<String>,
    xml_url: Option<String>,
    html_url: Option<String>,
    view: Option<ViewType>,
}

impl OutlineAttrs {
    fn name(&self) -> Option<String> {
        self.title
            .clone()
            .or_else(|| self.text.clone())
            .filter(|s| !s.trim().is_empty())
    }
    fn feed(&self) -> Option<OpmlFeed> {
        let url = self.xml_url.clone().filter(|u| !u.trim().is_empty())?;
        Some(OpmlFeed {
            xml_url: url.trim().to_string(),
            title: self.name(),
            html_url: self.html_url.clone().filter(|u| !u.is_empty()),
            view: self.view,
        })
    }
}

/// Read an `<outline>`'s attributes (names are case-insensitive).
fn attrs(e: &BytesStart<'_>) -> Result<OutlineAttrs, OpmlError> {
    let mut a = OutlineAttrs::default();
    for attr in e.attributes().with_checks(false) {
        let attr = attr.map_err(|e| OpmlError::Invalid(e.to_string()))?;
        let val = attr
            .normalized_value(quick_xml::XmlVersion::Implicit1_0)
            .map_err(|e| OpmlError::Invalid(e.to_string()))?
            .into_owned();
        // Attribute names are case-insensitive in the wild (xmlUrl vs xmlurl).
        match attr.key.as_ref().to_ascii_lowercase().as_str() {
            "text" => a.text = Some(val),
            "title" => a.title = Some(val),
            "xmlurl" => a.xml_url = Some(val),
            "htmlurl" => a.html_url = Some(val),
            "lumen:view" => a.view = val.trim().parse::<i64>().ok().map(ViewType::from_i64),
            _ => {}
        }
    }
    Ok(a)
}

/// Serialise a tree as OPML 2.0 with nested folders. Feeds without a title
/// are named by their URL; empty folders are kept.
pub fn export(doc: &OpmlDoc) -> String {
    let mut out = String::new();
    let _ = write!(
        out,
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<opml version=\"2.0\" xmlns:lumen=\"https://lumen.app/opml\">\n  <head>\n    <title>{}</title>\n    <dateCreated>{}</dateCreated>\n  </head>\n  <body>\n",
        escape(doc.title.as_deref().unwrap_or(DEFAULT_TITLE)),
        chrono::Utc::now().to_rfc2822()
    );
    write_nodes(&mut out, &doc.root, 2);
    out.push_str("  </body>\n</opml>\n");
    out
}

/// Write outlines at `depth` (two spaces per level).
fn write_nodes(out: &mut String, nodes: &[OpmlNode], depth: usize) {
    let pad = "  ".repeat(depth);
    for n in nodes {
        match n {
            OpmlNode::Feed(f) => {
                let title = escape(f.title.as_deref().unwrap_or(&f.xml_url));
                let _ = write!(
                    out,
                    "{pad}<outline type=\"rss\" text=\"{title}\" title=\"{title}\" xmlUrl=\"{}\"",
                    escape(f.xml_url.as_str())
                );
                if let Some(h) = &f.html_url {
                    let _ = write!(out, " htmlUrl=\"{}\"", escape(h.as_str()));
                }
                if let Some(v) = f.view.filter(|v| *v != ViewType::Articles) {
                    let _ = write!(out, " lumen:view=\"{}\"", v.as_i64());
                }
                out.push_str("/>\n");
            }
            OpmlNode::Folder { name, children } => {
                let name = escape(name.as_str());
                if children.is_empty() {
                    let _ = writeln!(out, "{pad}<outline text=\"{name}\" title=\"{name}\"/>");
                    continue;
                }
                let _ = writeln!(out, "{pad}<outline text=\"{name}\" title=\"{name}\">");
                write_nodes(out, children, depth + 1);
                let _ = writeln!(out, "{pad}</outline>");
            }
        }
    }
}

/// Download an OPML document (at most [`MAX_OPML_BYTES`]). A public Lumen
/// list's page (`/l/{slug}`, or its API address) is fetched as its OPML
/// version, and so is a legacy Lumen list page (`/public/lists/…`).
pub async fn fetch_opml(fetcher: &Fetcher, url: &str) -> Result<String, OpmlError> {
    let u = url::Url::parse(url.trim())
        .map_err(|_| OpmlError::Download("that isn't a valid address".into()))?;
    if !matches!(u.scheme(), "http" | "https") {
        return Err(OpmlError::Download("use an http(s) address".into()));
    }
    let target = opml_address(u);
    let page = fetcher
        .get(
            target.as_str(),
            MAX_OPML_BYTES,
            Some(Duration::from_secs(30)),
        )
        .await
        .map_err(|e| OpmlError::Download(format!("couldn't download it: {e}")))?;
    let text = String::from_utf8_lossy(&page.body).into_owned();
    if !text.contains("<opml") {
        return Err(OpmlError::Download(
            "that address doesn't serve an OPML file".into(),
        ));
    }
    Ok(text)
}

/// Where a list's OPML lives, for a list page address; other addresses
/// unchanged.
pub fn opml_address(u: url::Url) -> url::Url {
    let path = u.path().trim_end_matches('/').to_string();
    let mut v = u.clone();
    v.set_query(None);
    v.set_fragment(None);
    // The rebuild's web page and API addresses for a public list.
    if let Some(slug) = path.strip_prefix("/l/").filter(|s| !s.contains('/')) {
        v.set_path(&format!("/api/v1/public/lists/{slug}/opml"));
        return v;
    }
    if let Some(rest) = path.strip_prefix("/api/v1/public/lists/") {
        let slug = rest.split('/').next().unwrap_or_default();
        v.set_path(&format!("/api/v1/public/lists/{slug}/opml"));
        return v;
    }
    // Legacy Lumen list pages.
    if path.starts_with("/public/lists/") && !path.ends_with(".opml") {
        let p = path.trim_end_matches(".rss").trim_end_matches(".json");
        v.set_path(&format!("{p}.opml"));
        return v;
    }
    u
}

/// Keep only feeds for which `keep(url)` is true; drop folders left empty by
/// the filter (folders that were empty to begin with are dropped too).
pub fn retain_feeds(nodes: Vec<OpmlNode>, keep: &dyn Fn(&str) -> bool) -> Vec<OpmlNode> {
    nodes
        .into_iter()
        .filter_map(|n| match n {
            OpmlNode::Feed(f) => keep(&f.xml_url).then_some(OpmlNode::Feed(f)),
            OpmlNode::Folder { name, children } => {
                let children = retain_feeds(children, keep);
                (!children.is_empty()).then_some(OpmlNode::Folder { name, children })
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(url: &str, title: Option<&str>, view: Option<ViewType>) -> OpmlNode {
        OpmlNode::Feed(OpmlFeed {
            xml_url: url.into(),
            title: title.map(String::from),
            html_url: None,
            view,
        })
    }

    fn sample() -> OpmlDoc {
        OpmlDoc {
            title: Some("Mine & yours".into()),
            root: vec![
                OpmlNode::Folder {
                    name: "Tech".into(),
                    children: vec![
                        OpmlNode::Folder {
                            name: "Empty".into(),
                            children: vec![],
                        },
                        feed(
                            "https://a.example/rss",
                            Some("A <1>"),
                            Some(ViewType::Social),
                        ),
                    ],
                },
                feed("rsshub://github/issue/x/y", None, Some(ViewType::Articles)),
            ],
        }
    }

    #[test]
    fn export_round_trips() {
        let doc = sample();
        let xml = export(&doc);
        assert!(xml.contains("<title>Mine &amp; yours</title>"), "{xml}");
        assert!(xml.contains(r#"lumen:view="1""#));
        assert_eq!(
            xml.matches("lumen:view").count(),
            1,
            "only non-default views"
        );
        let back = parse(&xml).unwrap();
        // Untitled feeds come back named by their URL.
        let mut expected = doc.clone();
        if let OpmlNode::Feed(f) = &mut expected.root[1] {
            f.title = Some(f.xml_url.clone());
            f.view = None;
        }
        assert_eq!(back, expected);
    }

    #[test]
    fn layouts_and_rsshub_resolution() {
        let doc = sample();
        let flat = doc.arranged(OpmlLayout::Flat);
        assert_eq!(flat.root.len(), 2);
        assert!(flat.root.iter().all(|n| matches!(n, OpmlNode::Feed(_))));

        let views = doc.arranged(OpmlLayout::Views);
        let names: Vec<&str> = views
            .root
            .iter()
            .map(|n| match n {
                OpmlNode::Folder { name, .. } => name.as_str(),
                OpmlNode::Feed(_) => panic!("feeds belong in view folders"),
            })
            .collect();
        assert_eq!(names, vec!["Articles", "Social"]);
        assert_eq!(doc.arranged(OpmlLayout::Folders), doc);

        let mut resolved = doc.clone();
        resolved.resolve_rsshub_routes("https://hub.test/");
        assert_eq!(
            resolved.feeds()[1].xml_url,
            "https://hub.test/github/issue/x/y"
        );
    }

    #[test]
    fn deep_nesting_is_refused() {
        let deep = format!(
            "<opml><body>{}{}</body></opml>",
            "<outline text='f'>".repeat(MAX_DEPTH + 1),
            "</outline>".repeat(MAX_DEPTH + 1)
        );
        assert!(parse(&deep).is_err());
        let ok = format!(
            "<opml><body>{}{}</body></opml>",
            "<outline text='f'>".repeat(MAX_DEPTH),
            "</outline>".repeat(MAX_DEPTH)
        );
        assert!(parse(&ok).is_ok());
    }

    #[test]
    fn list_pages_map_to_their_opml() {
        let map = |u: &str| opml_address(url::Url::parse(u).unwrap()).to_string();
        assert_eq!(
            map("https://r.example/l/abc123"),
            "https://r.example/api/v1/public/lists/abc123/opml"
        );
        assert_eq!(
            map("https://r.example/api/v1/public/lists/abc123/feed.xml"),
            "https://r.example/api/v1/public/lists/abc123/opml"
        );
        assert_eq!(
            map("https://old.example/public/lists/7"),
            "https://old.example/public/lists/7.opml"
        );
        assert_eq!(
            map("https://x.example/subs.opml?x=1"),
            "https://x.example/subs.opml?x=1"
        );
    }

    #[test]
    fn retain_drops_emptied_folders() {
        let kept = retain_feeds(sample().root, &|u| u.starts_with("rsshub://"));
        assert_eq!(kept.len(), 1);
        assert!(matches!(&kept[0], OpmlNode::Feed(f) if f.xml_url.starts_with("rsshub://")));
    }
}
