use lumen_core::{
    opml::{self, OpmlNode},
    parse::parse_feed,
    suggest_view,
};
use lumen_db::{MediaKind, ViewType};

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

#[test]
fn rss2_relative_urls_sanitising_and_metadata() {
    let f = parse_feed(
        &fixture("rss2_relative_dupes.xml"),
        "https://blog.example.com/feed.xml",
    )
    .unwrap();
    assert_eq!(f.title.as_deref(), Some("Relative & Dupes"));
    assert_eq!(f.site_url.as_deref(), Some("https://blog.example.com/"));
    assert_eq!(f.language.as_deref(), Some("en-gb"));
    assert_eq!(f.ttl, Some(90));
    assert_eq!(
        f.websub_hub.as_deref(),
        Some("https://pubsubhubbub.appspot.com/")
    );

    let first = &f.entries[0];
    assert_eq!(first.title.as_deref(), Some("First <post>"));
    assert_eq!(
        first.url.as_deref(),
        Some("https://blog.example.com/posts/first")
    );
    assert_eq!(first.guid, "post-1");
    assert_eq!(first.author.as_deref(), Some("Ada"));
    let html = first.content_html.as_deref().unwrap();
    assert!(!html.contains("script") && !html.contains("evil"));
    assert!(html.contains("https://blog.example.com/img/a.png"));
    // Inline image extracted as media, tracking pixel ignored.
    assert_eq!(first.media.len(), 1);
    assert_eq!(first.media[0].url, "https://blog.example.com/img/a.png");

    // Duplicate GUID in the same document is parsed; the DB layer dedupes.
    assert_eq!(f.entries[1].guid, "post-1");

    // No title + invalid date.
    let untitled = &f.entries[2];
    assert!(untitled.title.is_none());
    assert_eq!(
        untitled.description.as_deref(),
        Some("No title, plain text only")
    );
    assert!(untitled.published_at.is_none());

    // Podcast enclosure.
    let ep = &f.entries[3];
    assert_eq!(ep.attachments.len(), 1);
    assert_eq!(ep.attachments[0].url, "https://cdn.example.com/ep1.mp3");
    assert_eq!(ep.attachments[0].mime.as_deref(), Some("audio/mpeg"));
}

#[test]
fn latin1_encoding_is_decoded() {
    let f = parse_feed(&fixture("latin1.xml"), "https://latin1.example/rss").unwrap();
    assert_eq!(f.title.as_deref(), Some("Café crème"));
    assert_eq!(f.entries[0].title.as_deref(), Some("Résumé"));
}

#[test]
fn atom_with_xml_base_enclosures_and_categories() {
    let f = parse_feed(
        &fixture("atom_xmlbase.xml"),
        "https://atom.example/blog/atom.xml",
    )
    .unwrap();
    assert_eq!(f.title.as_deref(), Some("Atom <b>Blog</b>"));
    assert_eq!(f.image.as_deref(), Some("https://atom.example/logo.png"));
    let e = &f.entries[0];
    assert_eq!(
        e.url.as_deref(),
        Some("https://atom.example/blog/entries/1")
    );
    assert_eq!(e.author.as_deref(), Some("Grace"));
    assert_eq!(e.categories, vec!["Rust".to_string()]);
    assert!(
        e.content_html
            .as_deref()
            .unwrap()
            .contains("https://atom.example/blog/about")
    );
    assert_eq!(e.attachments[0].url, "https://atom.example/files/talk.mp4");
}

#[test]
fn json_feed() {
    let f = parse_feed(&fixture("jsonfeed.json"), "https://json.example/feed.json").unwrap();
    assert_eq!(f.title.as_deref(), Some("JSON Feed Example"));
    assert_eq!(f.entries.len(), 2);
    assert_eq!(f.entries[0].author.as_deref(), Some("Lin"));
    assert!(f.entries[1].title.is_none());
    assert_eq!(
        f.entries[1].description.as_deref(),
        Some("Short social style post")
    );
}

#[test]
fn youtube_media_rss_suggests_videos() {
    let f = parse_feed(
        &fixture("mediarss_youtube.xml"),
        "https://www.youtube.com/feeds/videos.xml?channel_id=UC123",
    )
    .unwrap();
    let e = &f.entries[0];
    assert!(e.media.iter().any(|m| m.kind == MediaKind::Video));
    assert!(
        e.media
            .iter()
            .any(|m| m.preview_url.as_deref() == Some("https://i1.ytimg.com/vi/abc/hqdefault.jpg"))
    );
    assert_eq!(suggest_view(&f), ViewType::Videos);
}

#[test]
fn rss1_rdf() {
    let f = parse_feed(&fixture("rss1_rdf.xml"), "https://rdf.example/index.rdf").unwrap();
    assert_eq!(f.title.as_deref(), Some("RDF Site"));
    assert_eq!(f.entries[0].url.as_deref(), Some("https://rdf.example/a"));
}

#[test]
fn malformed_xml_is_an_error_not_a_panic() {
    assert!(parse_feed(&fixture("malformed.xml"), "https://x.example/").is_err());
    assert!(parse_feed(b"", "https://x.example/").is_err());
    assert!(
        parse_feed(
            b"<html><body>not a feed</body></html>",
            "https://x.example/"
        )
        .is_err()
    );
}

#[test]
fn opml_nested_folders_parse() {
    let doc = opml::parse(std::str::from_utf8(&fixture("nested.opml")).unwrap()).unwrap();
    assert_eq!(doc.title.as_deref(), Some("Export from another reader"));
    assert_eq!(doc.feed_count(), 5);
    let OpmlNode::Folder { name, children } = &doc.root[0] else {
        panic!("expected folder")
    };
    assert_eq!(name, "Tech");
    let OpmlNode::Folder {
        name,
        children: rust,
    } = &children[0]
    else {
        panic!()
    };
    assert_eq!(name, "Rust");
    let OpmlNode::Folder {
        name,
        children: wasm,
    } = &rust[0]
    else {
        panic!()
    };
    assert_eq!(name, "WASM");
    assert!(
        matches!(&wasm[0], OpmlNode::Feed(f) if f.xml_url == "https://leptos.example/feed.xml")
    );
    // Lower-case `xmlurl` attribute accepted.
    assert!(matches!(&rust[1], OpmlNode::Feed(f) if f.xml_url == "https://twir.example/rss.xml"));
    assert!(
        matches!(&children[1], OpmlNode::Folder { name, children } if name == "Empty folder" && children.is_empty())
    );
    assert!(
        matches!(&doc.root[1], OpmlNode::Feed(f) if f.title.as_deref() == Some("Top level & co"))
    );
    // Children of a feed outline are hoisted next to it.
    assert!(matches!(&doc.root[3], OpmlNode::Feed(f) if f.xml_url == "https://child.example/rss"));
}

#[test]
fn opml_rejects_non_opml() {
    assert!(opml::parse("<html></html>").is_err());
    assert!(opml::parse("<opml><body><outline text='x'></body></opml>").is_err());
}

#[test]
fn entry_author_links_language_and_extra_links() {
    let f = parse_feed(&fixture("jsonfeed.json"), "https://json.example/feed.json").unwrap();
    let one = &f.entries[0];
    assert_eq!(one.author_url.as_deref(), Some("https://json.example/lin"));
    assert_eq!(
        one.author_avatar.as_deref(),
        Some("https://json.example/lin.png")
    );
    assert_eq!(
        one.language.as_deref(),
        Some("en"),
        "falls back to the feed language"
    );
    let two = &f.entries[1];
    assert_eq!(two.extra_links.len(), 1);
    assert_eq!(two.extra_links[0].url, "https://json.example/quoted/9");
    assert_eq!(two.extra_links[0].kind.as_deref(), Some("quote"));
    let html = two.extra_links[0].content_html.as_deref().unwrap();
    assert!(html.contains("Quoted") && !html.contains("script"));

    let a = parse_feed(
        &fixture("atom_xmlbase.xml"),
        "https://atom.example/blog/atom.xml",
    )
    .unwrap();
    assert_eq!(
        a.entries[0].author_url.as_deref(),
        Some("https://atom.example/people/grace")
    );
}

#[test]
fn podcast_itunes_duration_and_artwork() {
    let f = parse_feed(
        &fixture("podcast_itunes.xml"),
        "https://pod.example/feed.xml",
    )
    .unwrap();
    assert_eq!(f.image.as_deref(), Some("https://pod.example/cover.jpg"));
    let ep2 = &f.entries[0];
    assert_eq!(ep2.attachments[0].duration_secs, Some(3723));
    assert_eq!(ep2.media[0].url, "https://pod.example/ep2.jpg");
    assert_eq!(f.entries[1].attachments[0].duration_secs, Some(754));
    assert_eq!(suggest_view(&f), ViewType::Audio);
    // `<podcast:transcript>`: the timed (VTT) one wins, resolved against the feed.
    let t = ep2.attachments.iter().find(|a| a.is_transcript()).unwrap();
    assert_eq!(t.url, "https://pod.example/ep2.vtt");
    assert_eq!(t.mime.as_deref(), Some("text/vtt"));
    assert_eq!(
        ep2.attachments.iter().filter(|a| a.is_transcript()).count(),
        1
    );
    assert!(ep2.attachments[0].is_audio());
    assert!(f.entries[1].attachments.iter().all(|a| !a.is_transcript()));
}

#[test]
fn duration_formats() {
    use lumen_core::parse::parse_duration;
    assert_eq!(parse_duration("1:02:03"), Some(3723));
    assert_eq!(parse_duration("62:03"), Some(3723));
    assert_eq!(parse_duration("754.4"), Some(754));
    assert_eq!(parse_duration(""), None);
    assert_eq!(parse_duration("abc"), None);
}
