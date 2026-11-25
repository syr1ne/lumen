//! OPML import/export with nested folders preserved in both directions.

use std::fmt::Write as _;

use lumen_db::{FolderNode, Tree, ViewType};
use quick_xml::{
    Reader,
    escape::escape,
    events::{BytesStart, Event},
};

/// A parsed OPML outline tree.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OpmlDoc {
    pub title: Option<String>,
    pub root: Vec<OpmlNode>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum OpmlNode {
    Folder {
        name: String,
        children: Vec<OpmlNode>,
    },
    Feed(OpmlFeed),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct OpmlFeed {
    pub xml_url: String,
    pub title: Option<String>,
    pub html_url: Option<String>,
    /// Lumen extension attribute (`lumen:view`), preserved on round-trip.
    pub view: Option<ViewType>,
}

impl OpmlDoc {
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
}

#[derive(Debug, thiserror::Error)]
#[error("invalid OPML: {0}")]
pub struct OpmlError(String);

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

    let mut reader = Reader::from_str(input);
    reader.config_mut().trim_text(true);
    let mut doc = OpmlDoc::default();
    let mut stack: Vec<Frame> = vec![];
    let (mut in_body, mut in_title, mut saw_opml) = (false, false, false);

    loop {
        match reader.read_event().map_err(|e| OpmlError(e.to_string()))? {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == "opml" => {
                saw_opml = true
            }
            Event::Start(e) if e.local_name().as_ref() == "body" => in_body = true,
            Event::End(e) if e.local_name().as_ref() == "body" => in_body = false,
            Event::Start(e) if e.local_name().as_ref() == "title" && !in_body => in_title = true,
            Event::End(e) if e.local_name().as_ref() == "title" => in_title = false,
            Event::Text(t) if in_title => {
                doc.title = Some(t.xml10_content().into_owned());
            }
            Event::Start(e) if in_body && e.local_name().as_ref() == "outline" => {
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
                    .ok_or_else(|| OpmlError("unbalanced outline".into()))?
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
        return Err(OpmlError("missing <opml> root element".into()));
    }
    Ok(doc)
}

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

fn attrs(e: &BytesStart<'_>) -> Result<OutlineAttrs, OpmlError> {
    let mut a = OutlineAttrs::default();
    for attr in e.attributes().with_checks(false) {
        let attr = attr.map_err(|e| OpmlError(e.to_string()))?;
        let val = attr
            .normalized_value(quick_xml::XmlVersion::Implicit1_0)
            .map_err(|e| OpmlError(e.to_string()))?
            .into_owned();
        // Attribute names are case-insensitive in the wild (xmlUrl vs xmlurl).
        match attr.key.as_ref().to_ascii_lowercase().as_str() {
            "text" => a.text = Some(val),
            "title" => a.title = Some(val),
            "xmlurl" => a.xml_url = Some(val),
            "htmlurl" => a.html_url = Some(val),
            "lumen:view" => a.view = val.parse::<i64>().ok().map(ViewType::from_i64),
            _ => {}
        }
    }
    Ok(a)
}

/// Serialise a subscription tree as OPML 2.0 with nested folders.
pub fn export(tree: &Tree, title: &str) -> String {
    export_nodes(&tree.folders, &tree.feeds, title)
}

/// Export with a layout and, optionally, `rsshub://` routes resolved against
/// an RSSHub instance (for readers that don't understand the shorthand).
pub fn export_with(
    tree: &Tree,
    title: &str,
    layout: lumen_types::OpmlLayout,
    rsshub: Option<&str>,
) -> String {
    use lumen_types::OpmlLayout;
    let resolve = |f: &lumen_db::FeedWithCount| {
        let mut f = f.clone();
        if let (Some(base), Some(route), true) =
            (rsshub, f.feed.rsshub_route.clone(), f.feed.is_rsshub)
        {
            f.feed.url = crate::rsshub::route_url(base, &route);
        }
        f
    };
    fn all_feeds(nodes: &[FolderNode], out: &mut Vec<lumen_db::FeedWithCount>) {
        for n in nodes {
            out.extend(n.feeds.iter().cloned());
            all_feeds(&n.children, out);
        }
    }
    fn map_tree(
        nodes: &[FolderNode],
        r: &dyn Fn(&lumen_db::FeedWithCount) -> lumen_db::FeedWithCount,
    ) -> Vec<FolderNode> {
        nodes
            .iter()
            .map(|n| FolderNode {
                folder: n.folder.clone(),
                unread: n.unread,
                children: map_tree(&n.children, r),
                feeds: n.feeds.iter().map(r).collect(),
            })
            .collect()
    }
    match layout {
        OpmlLayout::Folders => {
            let feeds: Vec<_> = tree.feeds.iter().map(resolve).collect();
            export_nodes(&map_tree(&tree.folders, &resolve), &feeds, title)
        }
        OpmlLayout::Flat | OpmlLayout::Views => {
            let mut feeds = tree.feeds.clone();
            all_feeds(&tree.folders, &mut feeds);
            let feeds: Vec<_> = feeds.iter().map(resolve).collect();
            if layout == OpmlLayout::Flat {
                return export_nodes(&[], &feeds, title);
            }
            let groups: Vec<FolderNode> = ViewType::ALL
                .iter()
                .enumerate()
                .filter_map(|(i, v)| {
                    let fs: Vec<_> = feeds
                        .iter()
                        .filter(|f| f.feed.view_type == *v)
                        .cloned()
                        .collect();
                    (!fs.is_empty()).then(|| FolderNode {
                        folder: lumen_db::Folder {
                            id: -(i as i64) - 1,
                            parent_id: None,
                            name: v.label().to_string(),
                            icon: None,
                            color: None,
                            sort_order: i as f64,
                            collapsed: false,
                            default_view: Some(*v),
                            settings: Default::default(),
                            created_at: 0,
                        },
                        unread: 0,
                        children: vec![],
                        feeds: fs,
                    })
                })
                .collect();
            export_nodes(&groups, &[], title)
        }
    }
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

/// Serialise a single folder subtree.
pub fn export_folder(node: &FolderNode) -> String {
    export_nodes(std::slice::from_ref(node), &[], &node.folder.name)
}

fn export_nodes(folders: &[FolderNode], feeds: &[lumen_db::FeedWithCount], title: &str) -> String {
    let mut out = String::new();
    let _ = write!(
        out,
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<opml version=\"2.0\" xmlns:lumen=\"https://lumen.app/opml\">\n  <head>\n    <title>{}</title>\n    <dateCreated>{}</dateCreated>\n  </head>\n  <body>\n",
        escape(title),
        chrono::Utc::now().to_rfc2822()
    );
    fn write_feed(out: &mut String, f: &lumen_db::Feed, depth: usize) {
        let pad = "  ".repeat(depth);
        let title = escape(f.display_title());
        let _ = write!(
            out,
            "{pad}<outline type=\"rss\" text=\"{title}\" title=\"{title}\" xmlUrl=\"{}\"",
            escape(f.url.as_str())
        );
        if let Some(h) = &f.site_url {
            let _ = write!(out, " htmlUrl=\"{}\"", escape(h.as_str()));
        }
        if f.view_type != ViewType::Articles {
            let _ = write!(out, " lumen:view=\"{}\"", f.view_type.as_i64());
        }
        out.push_str("/>\n");
    }
    fn write_folder(out: &mut String, n: &FolderNode, depth: usize) {
        let pad = "  ".repeat(depth);
        let name = escape(n.folder.name.as_str());
        if n.children.is_empty() && n.feeds.is_empty() {
            let _ = writeln!(out, "{pad}<outline text=\"{name}\" title=\"{name}\"/>");
            return;
        }
        let _ = writeln!(out, "{pad}<outline text=\"{name}\" title=\"{name}\">");
        for c in &n.children {
            write_folder(out, c, depth + 1);
        }
        for f in &n.feeds {
            write_feed(out, &f.feed, depth + 1);
        }
        let _ = writeln!(out, "{pad}</outline>");
    }
    for n in folders {
        write_folder(&mut out, n, 2);
    }
    for f in feeds {
        write_feed(&mut out, &f.feed, 2);
    }
    out.push_str("  </body>\n</opml>\n");
    out
}
