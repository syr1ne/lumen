//! Writing RSS 2.0, for feeds Lumen serves itself (public lists).
//!
//! Every element and attribute goes through quick-xml's writer, which escapes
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
    /// The channel's own address, written as `<atom:link rel="self">`.
    pub self_url: Option<String>,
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
            last_build: Some(Utc::now()),
            items: vec![Item {
                title: Some(nasty.into()),
                link: Some("https://site.example/post?a=1&b=<2>".into()),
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
