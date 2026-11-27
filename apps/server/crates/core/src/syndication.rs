//! Writing RSS 2.0 and JSON Feed 1.1, for feeds Lumen serves itself (public
//! lists).
//!
//! JSON Feed goes through `serde_json`, which escapes every string. Every
//! RSS element and attribute goes through quick-xml's writer, which escapes
//! text and attribute values; nothing is assembled by string concatenation.
//! Characters XML 1.0 can't carry at all (most control characters) are
//! dropped, so the output is always well formed.

use std::borrow::Cow;

use chrono::{DateTime, Utc};
use quick_xml::{
    Writer,
    events::{BytesDecl, BytesEnd, BytesStart, BytesText, Event},
};

/// An RSS channel.
#[derive(Debug, Clone, Default)]
pub struct Channel {
    /// The channel's name.
    pub title: String,
    /// The web page the channel belongs to.
    pub link: String,
    /// One or two sentences about the channel (RSS requires the element).
    pub description: String,
    /// The channel's own address, written as `<atom:link rel="self">`
    /// (JSON Feed: `feed_url`).
    pub self_url: Option<String>,
    /// A picture for the channel (RSS `<image>`, JSON Feed `icon`).
    pub image: Option<String>,
    /// When the content last changed.
    pub last_build: Option<DateTime<Utc>>,
    /// Items, newest first.
    pub items: Vec<Item>,
}

/// An RSS item.
#[derive(Debug, Clone, Default)]
pub struct Item {
    /// The item's title.
    pub title: Option<String>,
    /// The item's web page; also its `guid`.
    pub link: Option<String>,
    /// A stable id for an item without a link (JSON Feed requires one).
    pub id: Option<String>,
    /// Plain-text summary.
    pub description: Option<String>,
    /// When it was published.
    pub published: Option<DateTime<Utc>>,
    /// The feed it came from (`<source>`): its title and address.
    pub source: Option<(String, String)>,
}

/// Keeps only characters XML 1.0 allows (tab, newline, carriage return and
/// everything from U+0020 except U+FFFE / U+FFFF).
fn xml_chars(s: &str) -> Cow<'_, str> {
    let ok = |c: char| {
        matches!(c, '\t' | '\n' | '\r') || (c >= ' ' && c != '\u{FFFE}' && c != '\u{FFFF}')
    };
    if s.chars().all(ok) {
        Cow::Borrowed(s)
    } else {
        Cow::Owned(s.chars().filter(|c| ok(*c)).collect())
    }
}

type XmlWriter = Writer<Vec<u8>>;

fn write(w: &mut XmlWriter, event: Event<'_>) {
    w.write_event(event).expect("writing to a Vec can't fail");
}

/// `<name attrs…>text</name>`, text escaped.
fn text_element(w: &mut XmlWriter, name: &str, attrs: &[(&str, &str)], text: &str) {
    let text = xml_chars(text);
    let attrs: Vec<(&str, Cow<'_, str>)> = attrs.iter().map(|(k, v)| (*k, xml_chars(v))).collect();
    w.create_element(name)
        .with_attributes(attrs.iter().map(|(k, v)| (*k, v.as_ref())))
        .write_text_content(BytesText::new(&text))
        .expect("writing to a Vec can't fail");
}

/// Serialises a channel as an RSS 2.0 document (UTF-8).
pub fn rss(channel: &Channel) -> String {
    let mut w = Writer::new_with_indent(Vec::new(), b' ', 2);
    write(
        &mut w,
        Event::Decl(BytesDecl::new("1.0", Some("UTF-8"), None)),
    );
    write(
        &mut w,
        Event::Start(BytesStart::new("rss").with_attributes([
            ("version", "2.0"),
            ("xmlns:atom", "http://www.w3.org/2005/Atom"),
        ])),
    );
    write(&mut w, Event::Start(BytesStart::new("channel")));
    text_element(&mut w, "title", &[], &channel.title);
    text_element(&mut w, "link", &[], &channel.link);
    text_element(&mut w, "description", &[], &channel.description);
    if let Some(url) = &channel.self_url {
        let url = xml_chars(url);
        write(
            &mut w,
            Event::Empty(BytesStart::new("atom:link").with_attributes([
                ("href", url.as_ref()),
                ("rel", "self"),
                ("type", "application/rss+xml"),
            ])),
        );
    }
    if let Some(image) = &channel.image {
        write(&mut w, Event::Start(BytesStart::new("image")));
        text_element(&mut w, "url", &[], image);
        text_element(&mut w, "title", &[], &channel.title);
        text_element(&mut w, "link", &[], &channel.link);
        write(&mut w, Event::End(BytesEnd::new("image")));
    }
    if let Some(at) = channel.last_build {
        text_element(&mut w, "lastBuildDate", &[], &at.to_rfc2822());
    }
    text_element(&mut w, "generator", &[], "Lumen");
    for item in &channel.items {
        write(&mut w, Event::Start(BytesStart::new("item")));
        if let Some(title) = &item.title {
            text_element(&mut w, "title", &[], title);
        }
        if let Some(link) = &item.link {
            text_element(&mut w, "link", &[], link);
            text_element(&mut w, "guid", &[("isPermaLink", "true")], link);
        }
        if let Some(description) = &item.description {
            text_element(&mut w, "description", &[], description);
        }
        if let Some(at) = item.published {
            text_element(&mut w, "pubDate", &[], &at.to_rfc2822());
        }
        if let Some((title, url)) = &item.source {
            text_element(&mut w, "source", &[("url", url)], title);
        }
        write(&mut w, Event::End(BytesEnd::new("item")));
    }
    write(&mut w, Event::End(BytesEnd::new("channel")));
    write(&mut w, Event::End(BytesEnd::new("rss")));
    let mut out = String::from_utf8(w.into_inner()).expect("only UTF-8 was written");
    out.push('\n');
    out
}

/// The JSON Feed 1.1 `version` URL.
pub const JSON_FEED_VERSION: &str = "https://jsonfeed.org/version/1.1";

/// Serialises a channel as a JSON Feed 1.1 document. Items carry plain text
/// (`content_text`); the feed an item came from is in `_source` (an
/// extension: `title` and `url`).
pub fn json_feed(channel: &Channel) -> String {
    use serde_json::{Map, Value, json};
    let text = |s: &str| Value::String(s.to_owned());
    let mut feed = Map::new();
    feed.insert("version".into(), text(JSON_FEED_VERSION));
    feed.insert("title".into(), text(&channel.title));
    feed.insert("home_page_url".into(), text(&channel.link));
    if let Some(url) = &channel.self_url {
        feed.insert("feed_url".into(), text(url));
    }
    if !channel.description.is_empty() {
        feed.insert("description".into(), text(&channel.description));
    }
    if let Some(image) = &channel.image {
        feed.insert("icon".into(), text(image));
    }
    let items = channel
        .items
        .iter()
        .enumerate()
        .map(|(n, item)| {
            let mut out = Map::new();
            // JSON Feed needs an id; the link is the natural one.
            let id = item
                .link
                .clone()
                .or_else(|| item.id.clone())
                .unwrap_or_else(|| format!("{}#{n}", channel.link));
            out.insert("id".into(), Value::String(id));
            if let Some(link) = &item.link {
                out.insert("url".into(), text(link));
            }
            if let Some(title) = &item.title {
                out.insert("title".into(), text(title));
            }
            // One of content_text / content_html is required.
            out.insert(
                "content_text".into(),
                text(item.description.as_deref().unwrap_or_default()),
            );
            if let Some(at) = item.published {
                out.insert("date_published".into(), text(&at.to_rfc3339()));
            }
            if let Some((title, url)) = &item.source {
                out.insert("_source".into(), json!({ "title": title, "url": url }));
            }
            Value::Object(out)
        })
        .collect();
    feed.insert("items".into(), Value::Array(items));
    let mut out = serde_json::to_string_pretty(&Value::Object(feed)).expect("JSON serialises");
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_everything_and_parses_back() {
        let nasty = "<script>alert(\"x\")</script> & 'friends' \u{0}\u{1b}";
        let channel = Channel {
            title: nasty.into(),
            link: "https://reader.example/l/abc?a=1&b=2".into(),
            description: "d".into(),
            self_url: Some("https://reader.example/x?\"q\"=1&r".into()),
            image: Some("https://reader.example/i.png?a=1&b=2".into()),
            last_build: Some(Utc::now()),
            items: vec![Item {
                title: Some(nasty.into()),
                link: Some("https://site.example/post?a=1&b=<2>".into()),
                id: None,
                description: Some("a < b && c > d".into()),
                published: Some(Utc::now()),
                source: Some((
                    "Src \"&\" <x>".into(),
                    "https://site.example/feed?a&b".into(),
                )),
            }],
        };
        let xml = rss(&channel);
        assert!(!xml.contains("<script>"));
        assert!(xml.contains("&lt;script&gt;"));
        assert!(xml.contains("&amp;"));
        assert!(!xml.contains('\u{0}'));

        // A strict XML reader accepts it, and the text round-trips.
        let mut reader = quick_xml::Reader::from_str(&xml);
        loop {
            match reader.read_event().expect("well formed") {
                Event::Eof => break,
                _ => continue,
            }
        }
        let parsed = crate::parse_feed(xml.as_bytes(), "https://reader.example/feed.xml").unwrap();
        assert_eq!(parsed.entries.len(), 1);
        assert_eq!(
            parsed.entries[0].title.as_deref(),
            Some("<script>alert(\"x\")</script> & 'friends'")
        );
    }

    #[test]
    fn json_feed_is_valid_and_parses_back() {
        let channel = Channel {
            title: "Picks \"&\" <more>".into(),
            link: "https://reader.example/l/picks".into(),
            description: "Things I read".into(),
            self_url: Some("https://reader.example/l/picks/feed.json".into()),
            image: Some("https://reader.example/cover.png".into()),
            last_build: None,
            items: vec![
                Item {
                    title: Some("First \u{2028} </script>".into()),
                    link: Some("https://site.example/1".into()),
                    id: None,
                    description: Some("a < b".into()),
                    published: Some(Utc::now()),
                    source: Some(("Site".into(), "https://site.example/feed".into())),
                },
                Item {
                    title: Some("No link".into()),
                    id: Some("tag:reader.example,2026:7".into()),
                    ..Default::default()
                },
                Item::default(),
            ],
        };
        let text = json_feed(&channel);
        let doc: serde_json::Value = serde_json::from_str(&text).expect("valid JSON");
        assert_eq!(doc["version"], JSON_FEED_VERSION);
        assert_eq!(doc["title"], "Picks \"&\" <more>");
        assert_eq!(doc["feed_url"], "https://reader.example/l/picks/feed.json");
        assert_eq!(doc["icon"], "https://reader.example/cover.png");
        let items = doc["items"].as_array().unwrap();
        assert_eq!(items.len(), 3);
        // Every item has a string id and content (both required).
        for item in items {
            assert!(item["id"].as_str().is_some_and(|id| !id.is_empty()));
            assert!(item["content_text"].is_string());
        }
        assert_eq!(items[0]["id"], "https://site.example/1");
        assert_eq!(items[0]["_source"]["url"], "https://site.example/feed");
        assert_eq!(items[1]["id"], "tag:reader.example,2026:7");
        assert_eq!(items[2]["id"], "https://reader.example/l/picks#2");
        let published = items[0]["date_published"].as_str().unwrap();
        assert!(chrono::DateTime::parse_from_rfc3339(published).is_ok());

        // Lumen's own parser reads it back as a JSON Feed.
        let parsed = crate::parse_feed(text.as_bytes(), "https://reader.example/x.json").unwrap();
        assert_eq!(parsed.title.as_deref(), Some("Picks \"&\" <more>"));
        assert_eq!(parsed.entries.len(), 3);
        // (The parser folds the line separator into a space.)
        assert_eq!(parsed.entries[0].title.as_deref(), Some("First </script>"));
    }

    #[test]
    fn rss_carries_the_image() {
        let xml = rss(&Channel {
            title: "T".into(),
            image: Some("https://reader.example/i.png".into()),
            ..Default::default()
        });
        assert!(xml.contains("<image>"));
        assert!(xml.contains("<url>https://reader.example/i.png</url>"));
    }

    #[test]
    fn empty_channel() {
        let xml = rss(&Channel {
            title: "Empty".into(),
            ..Default::default()
        });
        assert!(xml.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"));
        assert!(xml.contains("<rss version=\"2.0\""));
        assert!(!xml.contains("<item>"));
    }
}
