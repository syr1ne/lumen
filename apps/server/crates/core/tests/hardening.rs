//! Hostile input: feeds, HTML and addresses written to attack the reader or
//! the server. Each case is a regression test for a hardening check.

use lumen_core::{
    FetchError, FetchOutcome, FetchSettings, Fetcher, Guard, PrivateNetworks, Validators,
    parse_feed, sanitize::sanitize_html,
};
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{method, path},
};

// ── XML ─────────────────────────────────────────────────────────────────────

/// "Billion laughs": nested entity definitions must not be expanded.
#[test]
fn entity_expansion_is_not_performed() {
    let xml = br#"<?xml version="1.0"?>
<!DOCTYPE lolz [
 <!ENTITY lol "lol">
 <!ENTITY lol2 "&lol;&lol;&lol;&lol;&lol;&lol;&lol;&lol;&lol;&lol;">
 <!ENTITY lol3 "&lol2;&lol2;&lol2;&lol2;&lol2;&lol2;&lol2;&lol2;&lol2;&lol2;">
 <!ENTITY lol4 "&lol3;&lol3;&lol3;&lol3;&lol3;&lol3;&lol3;&lol3;&lol3;&lol3;">
 <!ENTITY lol5 "&lol4;&lol4;&lol4;&lol4;&lol4;&lol4;&lol4;&lol4;&lol4;&lol4;">
 <!ENTITY lol6 "&lol5;&lol5;&lol5;&lol5;&lol5;&lol5;&lol5;&lol5;&lol5;&lol5;">
 <!ENTITY lol7 "&lol6;&lol6;&lol6;&lol6;&lol6;&lol6;&lol6;&lol6;&lol6;&lol6;">
 <!ENTITY lol8 "&lol7;&lol7;&lol7;&lol7;&lol7;&lol7;&lol7;&lol7;&lol7;&lol7;">
 <!ENTITY lol9 "&lol8;&lol8;&lol8;&lol8;&lol8;&lol8;&lol8;&lol8;&lol8;&lol8;">
]>
<rss version="2.0"><channel><title>&lol9;</title>
<item><guid>a</guid><title>&lol9;</title><description>&lol9;</description></item>
</channel></rss>"#;
    // Either refused or parsed without expansion; never gigabytes of "lol".
    if let Ok(feed) = parse_feed(xml, "https://x.test/feed") {
        let size = feed.title.as_deref().map_or(0, str::len)
            + feed
                .entries
                .iter()
                .map(|e| {
                    e.title.as_deref().map_or(0, str::len)
                        + e.content_html.as_deref().map_or(0, str::len)
                })
                .sum::<usize>();
        assert!(size < 10_000, "entities were expanded: {size} bytes");
    }
}

/// External entities (XXE) must never be read.
#[test]
fn external_entities_are_not_read() {
    let xml = br#"<?xml version="1.0"?>
<!DOCTYPE r [ <!ENTITY xxe SYSTEM "file:///etc/passwd"> ]>
<rss version="2.0"><channel><title>t</title>
<item><guid>a</guid><title>&xxe;</title><description>&xxe;</description></item>
</channel></rss>"#;
    if let Ok(feed) = parse_feed(xml, "https://x.test/feed") {
        let dump = format!("{feed:?}");
        assert!(!dump.contains("root:"), "{dump}");
    }
}

// ── URLs stored from feeds ──────────────────────────────────────────────────

/// Every address a feed hands over ends up in an `href` or a player, so only
/// web addresses are kept: Media RSS content and thumbnails, enclosures,
/// JSON Feed authors' pages and avatars.
#[test]
fn feed_addresses_are_web_addresses_only() {
    let rss = br#"<?xml version="1.0"?>
<rss version="2.0" xmlns:media="http://search.yahoo.com/mrss/"><channel><title>t</title>
<item><guid>a</guid><title>A</title>
<media:content url="javascript:alert(1)" type="video/mp4"/>
<media:content url="data:image/svg+xml,&lt;svg onload=alert(1)&gt;" type="image/svg+xml"/>
<media:group><media:thumbnail url="javascript:alert(2)"/></media:group>
<enclosure url="javascript:alert(3)" type="audio/mpeg" length="1"/>
<media:content url="https://ok.test/v.mp4" type="video/mp4"/>
</item></channel></rss>"#;
    let feed = parse_feed(rss, "https://x.test/feed").unwrap();
    let e = &feed.entries[0];
    let urls: Vec<&str> = e
        .media
        .iter()
        .flat_map(|m| [Some(m.url.as_str()), m.preview_url.as_deref()])
        .flatten()
        .chain(e.attachments.iter().map(|a| a.url.as_str()))
        .collect();
    assert!(urls.contains(&"https://ok.test/v.mp4"), "{urls:?}");
    for u in &urls {
        assert!(u.starts_with("https://"), "kept {u:?}");
    }

    let json = br#"{"version":"https://jsonfeed.org/version/1.1","title":"t",
      "items":[{"id":"1","url":"https://x.test/1","content_text":"x",
        "authors":[{"name":"a","url":"javascript:alert(1)","avatar":"javascript:alert(2)"}]},
       {"id":"2","url":"https://x.test/2","content_text":"y",
        "authors":[{"name":"b","url":"/people/b","avatar":"https://x.test/b.png"}]}]}"#;
    let feed = parse_feed(json, "https://x.test/feed.json").unwrap();
    assert_eq!(feed.entries[0].author_url, None);
    assert_eq!(feed.entries[0].author_avatar, None);
    assert_eq!(
        feed.entries[1].author_url.as_deref(),
        Some("https://x.test/people/b")
    );
    assert_eq!(
        feed.entries[1].author_avatar.as_deref(),
        Some("https://x.test/b.png")
    );
}

// ── HTML ────────────────────────────────────────────────────────────────────

#[test]
fn sanitizer_refuses_the_usual_vectors() {
    let base = url::Url::parse("https://blog.test/post").unwrap();
    let cases = [
        r#"<img src=x onerror=alert(1)>"#,
        r#"<a href="javascript:alert(1)">x</a>"#,
        r#"<a href="jav&#x09;ascript:alert(1)">x</a>"#,
        r#"<a href="  JaVaScRiPt:alert(1)">x</a>"#,
        r#"<a href="vbscript:msgbox(1)">x</a>"#,
        r#"<a href="data:text/html;base64,PHNjcmlwdD5hbGVydCgxKTwvc2NyaXB0Pg==">x</a>"#,
        r#"<svg><script>alert(1)</script></svg>"#,
        r#"<svg onload=alert(1)></svg>"#,
        r#"<math><mtext><table><mglyph><style><img src=x onerror=alert(1)>"#,
        r#"<style>body{background:url(javascript:alert(1))}</style>"#,
        r#"<base href="javascript:alert(1)//">"#,
        r#"<iframe srcdoc="<script>alert(1)</script>"></iframe>"#,
        r#"<iframe src="javascript:alert(1)"></iframe>"#,
        r#"<iframe src="https://www.youtube.com.evil.test/embed/x"></iframe>"#,
        r#"<iframe src="https://www.youtube.com:8443/embed/x"></iframe>"#,
        r#"<form action="https://evil.test"><input name=p></form>"#,
        r#"<meta http-equiv="refresh" content="0;url=https://evil.test">"#,
        r#"<object data="https://evil.test/x.swf"></object>"#,
        r#"<embed src="https://evil.test/x.swf">"#,
        r#"<link rel=stylesheet href="https://evil.test/x.css">"#,
        r#"<p style="background-image:url(https://t.test/p.gif)">x</p>"#,
        r#"<p style="color:red;background:u\72l(https://t.test/p.gif)">x</p>"#,
        r#"<p style="position:fixed;top:0;left:0;width:100%;height:100%">x</p>"#,
        r#"<video poster="javascript:alert(1)" src="javascript:alert(2)"></video>"#,
        r#"<img srcset="javascript:alert(1) 1x">"#,
        r#"<a href="https://ok.test/" target="_top" ping="https://t.test">x</a>"#,
        r#"<details open ontoggle=alert(1)>x</details>"#,
        r#"<noscript><p title="</noscript><img src=x onerror=alert(1)>"></noscript>"#,
    ];
    for html in cases {
        let out = sanitize_html(html, Some(&base)).to_ascii_lowercase();
        for bad in [
            "<script",
            "javascript:",
            "vbscript:",
            "onerror",
            "onload",
            "ontoggle",
            "<svg",
            "<math",
            "<style",
            "<base",
            "srcdoc",
            "<form",
            "<input",
            "<meta",
            "<object",
            "<embed",
            "<link",
            "url(",
            "position",
            "evil.test",
            "target=",
            "ping=",
            "data:text",
        ] {
            assert!(!out.contains(bad), "{html} → {out} (kept {bad})");
        }
    }
}

// ── The SSRF guard ──────────────────────────────────────────────────────────

fn strict() -> Fetcher {
    Fetcher::new(
        &FetchSettings::default(),
        Guard::new(PrivateNetworks::Block, [""; 0]),
    )
    .unwrap()
}

/// Loopback, private and metadata addresses in every spelling the URL
/// parser accepts are refused before anything is sent.
#[tokio::test]
async fn address_spellings_are_refused() {
    let f = strict();
    for u in [
        "http://127.0.0.1/",
        "http://2130706433/",
        "http://0x7f000001/",
        "http://017700000001/",
        "http://127.1/",
        "http://0/",
        "http://[::1]/",
        "http://[::ffff:127.0.0.1]/",
        "http://[::ffff:7f00:1]/",
        "http://[0:0:0:0:0:ffff:a9fe:a9fe]/",
        "http://169.254.169.254/latest/meta-data/",
        "http://[fe80::1]/",
        "http://[fd00:ec2::254]/",
        "http://100.100.100.200/",
        "http://10.0.0.1/",
        "http://192.168.0.1/",
        "http://[64:ff9b::7f00:1]/",
        "http://[2002:7f00:1::]/",
        "http://localhost/",
        "http://localhost./",
    ] {
        match f.get(u, 1024, None).await {
            Err(FetchError::Request(_)) => {}
            other => panic!("{u}: {other:?}"),
        }
    }
    for u in [
        "file:///etc/passwd",
        "gopher://127.0.0.1:6379/",
        "ftp://x.test/",
    ] {
        assert!(f.get(u, 1024, None).await.is_err(), "{u}");
    }
}

/// A redirect into the private network is refused at the hop, by IP literal
/// and by name.
#[tokio::test]
async fn redirects_are_checked_at_every_hop() {
    let server = MockServer::start().await;
    for (from, to) in [
        ("/to-metadata", "http://169.254.169.254/latest/meta-data/"),
        ("/to-loopback", "http://127.0.0.2:1/"),
        ("/to-localhost", "http://localhost:1/"),
        ("/to-file", "file:///etc/passwd"),
    ] {
        Mock::given(method("GET"))
            .and(path(from))
            .respond_with(ResponseTemplate::new(302).insert_header("location", to))
            .mount(&server)
            .await;
    }
    // The mock itself is reachable as an allowed host, the way an operator
    // allows one LAN host.
    let f = Fetcher::new(
        &FetchSettings::default(),
        Guard::new(PrivateNetworks::Block, ["127.0.0.1"]),
    )
    .unwrap();
    for from in ["/to-metadata", "/to-loopback", "/to-localhost", "/to-file"] {
        let url = format!("{}{from}", server.uri());
        let r = f.fetch(&url, &Validators::default()).await;
        assert!(
            matches!(r, Err(FetchError::Request(_))),
            "{from}: {:?}",
            r.map(|o| matches!(o, FetchOutcome::Fetched(_)))
        );
    }
}

/// An RSSHub instance's host is reachable on the private network, but only
/// on the instance's own port: allowing `http://rsshub:1200` (or a
/// loopback address) must not open every other service on that host.
#[tokio::test]
async fn rsshub_allowance_is_limited_to_the_instance_port() {
    let hub = MockServer::start().await;
    let other = MockServer::start().await;
    for s in [&hub, &other] {
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_string("ok"))
            .mount(s)
            .await;
    }
    let guard = Guard::new(PrivateNetworks::Block, [""; 0]);
    guard.set_rsshub_instances([hub.uri().as_str()]);
    let f = Fetcher::new(&FetchSettings::default(), guard).unwrap();
    assert!(f.get(&format!("{}/x", hub.uri()), 1024, None).await.is_ok());
    let r = f.get(&format!("{}/x", other.uri()), 1024, None).await;
    assert!(matches!(r, Err(FetchError::Request(_))), "{r:?}");
}

/// Compressed bodies are limited after decompression: a small gzip bomb
/// can't make the server hold more than the limit.
#[tokio::test]
async fn decompression_is_bounded() {
    use std::io::Write;
    let server = MockServer::start().await;
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    gz.write_all(&vec![b' '; 4 * 1024 * 1024]).unwrap();
    let body = gz.finish().unwrap();
    assert!(body.len() < 64 * 1024);
    Mock::given(method("GET"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-encoding", "gzip")
                .set_body_raw(body, "application/rss+xml"),
        )
        .mount(&server)
        .await;
    let f = Fetcher::new(
        &FetchSettings::default(),
        Guard::new(PrivateNetworks::Block, ["127.0.0.1"]),
    )
    .unwrap();
    let r = f
        .get(&format!("{}/bomb", server.uri()), 1024 * 1024, None)
        .await;
    assert!(matches!(r, Err(FetchError::TooLarge { .. })), "{r:?}");
}

/// One deadline covers the whole fetch: a chain of slow redirects can't get
/// a fresh timeout at every hop.
#[tokio::test]
async fn the_timeout_covers_every_redirect_hop() {
    use std::time::{Duration, Instant};
    let server = MockServer::start().await;
    for hop in 0..4 {
        Mock::given(method("GET"))
            .and(path(format!("/hop{hop}")))
            .respond_with(
                ResponseTemplate::new(302)
                    .insert_header("location", format!("/hop{}", hop + 1).as_str())
                    .set_delay(Duration::from_millis(400)),
            )
            .mount(&server)
            .await;
    }
    Mock::given(method("GET"))
        .and(path("/hop4"))
        .respond_with(ResponseTemplate::new(200).set_body_string("ok"))
        .mount(&server)
        .await;
    let f = Fetcher::new(
        &FetchSettings::default(),
        Guard::new(PrivateNetworks::Block, ["127.0.0.1"]),
    )
    .unwrap();
    let url = format!("{}/hop0", server.uri());
    // Each hop alone is well within a second; all four together aren't.
    let started = Instant::now();
    let r = f.get(&url, 1024, Some(Duration::from_secs(1))).await;
    assert!(matches!(r, Err(FetchError::Request(_))), "{r:?}");
    assert!(started.elapsed() < Duration::from_millis(1500));
    assert!(
        f.get(&url, 1024, Some(Duration::from_secs(5)))
            .await
            .is_ok()
    );
}

/// Discovery probes a dozen common feed paths at once and reads only the
/// start of each answer: a site can't make one discovery hold a dozen
/// full-size bodies (and a large feed is still found).
#[tokio::test]
async fn discovery_probes_read_only_the_start() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            "<html><head><title>No links</title></head><body>hi</body></html>",
            "text/html",
        ))
        .mount(&server)
        .await;
    let mut huge =
        String::from(r#"<?xml version="1.0"?><rss version="2.0"><channel><title>Big</title>"#);
    huge.push_str(&" ".repeat(lumen_core::fetch::MAX_BODY_BYTES + 1024));
    Mock::given(method("GET"))
        .and(path("/feed"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(huge, "application/rss+xml"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    let f = Fetcher::new(
        &FetchSettings::default(),
        Guard::new(PrivateNetworks::Block, ["127.0.0.1"]),
    )
    .unwrap();
    let found = lumen_core::discover::discover(&f, &format!("{}/", server.uri()))
        .await
        .unwrap();
    let urls: Vec<&str> = found.iter().map(|c| c.url.as_str()).collect();
    assert_eq!(urls, [format!("{}/feed", server.uri())]);
}
