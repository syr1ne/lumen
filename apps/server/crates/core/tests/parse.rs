//! Feed parsing against fixture documents.

use lumen_core::{MediaKind, ViewType, parse::updates_per_week, parse_feed, suggest_view};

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
    // The title is `type="html"` with the markup escaped twice. feed-rs 3.1
    // unescapes such text once more (double-escaped feeds are common), so the
    // `<b>` is markup and drops out; with 3.0 it stayed as literal text.
    assert_eq!(f.title.as_deref(), Some("Atom Blog"));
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

#[test]
fn update_rate_from_entry_dates() {
    let mut f = lumen_core::ParsedFeed::default();
    assert_eq!(updates_per_week(&f), None);
    let week = 7 * 86_400_000;
    for t in [0, week, 2 * week] {
        f.entries.push(lumen_core::ParsedEntry {
            published_at: Some(t),
            ..Default::default()
        });
    }
    assert_eq!(updates_per_week(&f), Some(1.0));
}

#[test]
fn parsed_types_serialise_for_the_store() {
    let f = parse_feed(
        &fixture("podcast_itunes.xml"),
        "https://pod.example/feed.xml",
    )
    .unwrap();
    let json = serde_json::to_string(&f).unwrap();
    let back: lumen_core::ParsedFeed = serde_json::from_str(&json).unwrap();
    assert_eq!(back, f);
}

#[test]
fn empty_extension_elements_dont_break_a_feed() {
    // Large podcast feeds (The Daily, Radiolab) carry empty iTunes elements
    // that feed-rs refuses; the feed still parses.
    let xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd">
<channel><title>Pod</title><link>https://pod.example/</link>
<itunes:summary></itunes:summary><itunes:subtitle></itunes:subtitle>
<itunes:category text="News"><itunes:category text="Daily News"></itunes:category></itunes:category>
<item><title>Episode 1</title><guid>e1</guid><itunes:summary></itunes:summary>
<description><![CDATA[<p>Notes</p><p></p>]]></description>
<enclosure url="https://pod.example/e1.mp3" type="audio/mpeg" length="1"/></item>
</channel></rss>"#;
    let f = parse_feed(xml, "https://pod.example/feed.xml").expect("parses");
    assert_eq!(f.title.as_deref(), Some("Pod"));
    assert_eq!(f.entries.len(), 1);
    assert_eq!(f.entries[0].title.as_deref(), Some("Episode 1"));
}

#[test]
fn empty_atom_text_elements_dont_break_a_feed() {
    // Jekyll's feed (geohot.github.io/blog/feed) writes
    // `<summary type="html"><![CDATA[]]></summary>` for posts without an
    // excerpt; feed-rs refuses any empty Atom text element and with it the
    // whole feed. The other posts, and what the empty ones do have, are kept.
    let xml = br#"<?xml version="1.0" encoding="utf-8"?><feed xmlns="http://www.w3.org/2005/Atom"><title type="html">Blog</title><id>https://blog.example/feed.xml</id><updated>2026-12-01T12:06:40+03:00</updated><link href="https://blog.example/" rel="alternate" type="text/html"/>
<entry><title type="html">With excerpt</title><link href="https://blog.example/a.html"/><id>https://blog.example/a</id><updated>2026-12-01T00:00:00Z</updated><content type="html" xml:base="https://blog.example/a.html"><![CDATA[<p>Body A</p>]]></content><author><name></name></author><summary type="html"><![CDATA[Excerpt A]]></summary></entry>
<entry><title type="html">No excerpt</title><link href="https://blog.example/b.html"/><id>https://blog.example/b</id><updated>2026-11-01T00:00:00Z</updated><content type="html"><![CDATA[<p>Body B</p>]]></content><summary type="html"><![CDATA[]]></summary></entry>
<entry><title type="html">Empty in other ways</title><link href="https://blog.example/c.html"/><id>https://blog.example/c</id><updated>2026-10-01T00:00:00Z</updated><summary type="html"> </summary><content type="html"/><rights></rights></entry>
<entry><title></title><link href="https://blog.example/d.html"/><id>https://blog.example/d</id><updated>2026-09-01T00:00:00Z</updated><content type="html"><![CDATA[<p>Body D</p>]]></content></entry>
<entry><title>Elsewhere</title><link href="https://blog.example/e.html"/><id>https://blog.example/e</id><updated>2026-08-01T00:00:00Z</updated><content type="text/html" src="https://blog.example/e.html"/></entry>
</feed>"#;
    let f = parse_feed(xml, "https://blog.example/feed").expect("parses");
    assert_eq!(f.title.as_deref(), Some("Blog"));
    let titles: Vec<_> = f.entries.iter().map(|e| e.title.as_deref()).collect();
    assert_eq!(
        titles,
        [
            Some("With excerpt"),
            Some("No excerpt"),
            Some("Empty in other ways"),
            None,
            Some("Elsewhere")
        ]
    );
    let a = &f.entries[0];
    assert!(a.content_html.as_deref().unwrap().contains("Body A"));
    assert_eq!(a.description.as_deref(), Some("Excerpt A"));
    let b = &f.entries[1];
    assert!(b.content_html.as_deref().unwrap().contains("Body B"));
    assert_eq!(
        f.entries[3].url.as_deref(),
        Some("https://blog.example/d.html")
    );
}

#[test]
fn inline_videos_become_media() {
    // RSSHub's Instagram reels: no `<img>`, only a `<video>` with a poster.
    let xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0"><channel><title>Reels</title><link>https://ig.example/</link>
<item><title>Reel</title><link>https://ig.example/p/1</link><guid>1</guid>
<description><![CDATA[<video controls preload="metadata" poster="/p1.jpg"><source src="/v1.mp4" type="video/mp4"></video>]]></description></item>
<item><title>Poster only</title><link>https://ig.example/p/2</link><guid>2</guid>
<description><![CDATA[<p>Hi</p><video poster="https://cdn.example/p2.jpg"></video>]]></description></item>
<item><title>Both</title><link>https://ig.example/p/3</link><guid>3</guid>
<description><![CDATA[<img src="https://cdn.example/a.jpg"><video src="https://cdn.example/v3.mp4" poster="https://cdn.example/a.jpg"></video><video poster="https://cdn.example/a.jpg"></video>]]></description></item>
</channel></rss>"#;
    let f = parse_feed(xml, "https://ig.example/feed").unwrap();

    let reel = &f.entries[0].media;
    assert_eq!(reel.len(), 1);
    assert_eq!(reel[0].kind, MediaKind::Video);
    assert_eq!(reel[0].url, "https://ig.example/v1.mp4");
    assert_eq!(reel[0].mime.as_deref(), Some("video/mp4"));
    assert_eq!(
        reel[0].preview_url.as_deref(),
        Some("https://ig.example/p1.jpg")
    );

    let poster = &f.entries[1].media;
    assert_eq!(poster.len(), 1);
    assert_eq!(poster[0].kind, MediaKind::Image);
    assert_eq!(poster[0].url, "https://cdn.example/p2.jpg");

    // The image first, then the video; the poster-only copy of the image is skipped.
    let both: Vec<_> = f.entries[2]
        .media
        .iter()
        .map(|m| (m.kind, m.url.as_str()))
        .collect();
    assert_eq!(
        both,
        vec![
            (MediaKind::Image, "https://cdn.example/a.jpg"),
            (MediaKind::Video, "https://cdn.example/v3.mp4"),
        ]
    );
}

/// Items with no guid, link or title (only a description or an enclosure).
const DESCRIPTION_ONLY: &str = r#"<?xml version="1.0"?>
<rss version="2.0"><channel><title>Status</title><link>https://status.example/</link>
<item><description>Power is back on.</description></item>
<item><description>Power is out.</description><pubDate>Mon, 25 Nov 2026 10:00:00 GMT</pubDate></item>
<item><enclosure url="https://status.example/a.mp3" type="audio/mpeg" length="1"/></item>
<item><enclosure url="https://status.example/b.mp3" type="audio/mpeg" length="1"/></item>
</channel></rss>"#;

#[test]
fn entries_without_guid_link_or_title_get_stable_ids() {
    let url = "https://status.example/feed.xml";
    let ids = |body: &str| -> Vec<String> {
        parse_feed(body.as_bytes(), url)
            .unwrap()
            .entries
            .into_iter()
            .map(|e| e.guid)
            .collect()
    };
    let first = ids(DESCRIPTION_ONLY);
    assert_eq!(first, ids(DESCRIPTION_ONLY));
    assert!(first.iter().all(|g| !g.is_empty()), "{first:?}");
    let mut distinct = first.clone();
    distinct.sort();
    distinct.dedup();
    assert_eq!(distinct.len(), 4, "{first:?}");
    // An item keeps its id when the items around it change, and when the
    // feed stamps it with a new date.
    let alone = r#"<rss version="2.0"><channel><title>Status</title>
<item><description>Power is out.</description><pubDate>Tue, 26 Nov 2026 08:00:00 GMT</pubDate></item>
</channel></rss>"#;
    assert_eq!(ids(alone)[0], first[1]);
}

#[test]
fn ids_of_entries_with_a_guid_link_or_title_are_unchanged() {
    // The ids these items have always had: changing them would store every
    // existing entry again.
    let xml = r#"<?xml version="1.0"?>
<rss version="2.0"><channel><title>T</title><link>https://site.example/</link>
<item><guid>tag:site.example,2026:1</guid><title>Has guid</title><link>https://site.example/1</link></item>
<item><title>Link and title</title><link>https://site.example/2</link></item>
<item><link>https://site.example/3</link><description>Link only</description></item>
<item><title>Title only</title><description>d</description></item>
<item><guid>  </guid><title>Blank guid</title></item>
</channel></rss>"#;
    let ids: Vec<String> = parse_feed(xml.as_bytes(), "https://site.example/feed.xml")
        .unwrap()
        .entries
        .into_iter()
        .map(|e| e.guid)
        .collect();
    assert_eq!(
        ids,
        [
            "tag:site.example,2026:1",
            "84031a462d8c7ba4f201c60e5864dd3f",
            "167c3d4305044f039f85b36fe712e10d",
            "1d6369e98d60bdba437bb0056836a15",
            "d9b34c24b5b0c65b8b6c288a78eefbf1",
        ]
    );
}
