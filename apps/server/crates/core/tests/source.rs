//! Discovery, RSSHub routes and downloads against a local mock server.
//!
//! The mock listens on 127.0.0.1. Tests keep private networks blocked and
//! allow only that literal, the way an operator allows one host.

use lumen_core::{
    FetchSettings, Fetcher, Guard, PrivateNetworks, RsshubInstance, RsshubSettings, SourceError,
    discover::discover, discover_input, fetch_feed, opml, rsshub,
};
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{method, path, query_param},
};

fn fetcher() -> Fetcher {
    let guard = Guard::new(PrivateNetworks::Block, ["127.0.0.1"]);
    Fetcher::new(&FetchSettings::default(), guard).unwrap()
}

fn rss(items: &[(&str, &str)]) -> String {
    let items: String = items
        .iter()
        .map(|(guid, title)| {
            format!("<item><guid>{guid}</guid><title>{title}</title><link>https://site.test/{guid}</link></item>")
        })
        .collect();
    format!(
        r#"<?xml version="1.0"?><rss version="2.0"><channel><title>Mock</title><link>https://site.test/</link><description>d</description>{items}</channel></rss>"#
    )
}

#[tokio::test]
async fn discovery_from_html_page() {
    let server = MockServer::start().await;
    Mock::given(path("/"))
        .respond_with(ResponseTemplate::new(200).insert_header("content-type", "text/html").set_body_string(
            r#"<html><head><title>Site</title><link rel="alternate" type="application/atom+xml" href="/atom.xml"></head></html>"#,
        ))
        .mount(&server)
        .await;
    let found = discover(&fetcher(), &server.uri()).await.unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].url, format!("{}/atom.xml", server.uri()));
    assert_eq!(found[0].title.as_deref(), Some("Site"));
}

/// A WordPress page links its REST API and oEmbed as `alternate` too: only
/// the feeds are offered. A link of a plain JSON or XML type is offered
/// when its address serves a feed.
#[tokio::test]
async fn discovery_offers_only_links_that_are_feeds() {
    let server = MockServer::start().await;
    Mock::given(path("/post/"))
        .respond_with(ResponseTemplate::new(200).insert_header("content-type", "text/html").set_body_string(
            r#"<html><head><title>Blog</title>
            <link rel="alternate" type="application/rss+xml" title="Blog Feed" href="/feed/">
            <link rel="alternate" title="JSON" type="application/json" href="/wp-json/wp/v2/posts/2">
            <link rel="alternate" title="oEmbed (JSON)" type="application/json+oembed" href="/wp-json/oembed/1.0/embed">
            <link rel="alternate" title="oEmbed (XML)" type="text/xml+oembed" href="/wp-json/oembed/1.0/embed?format=xml">
            <link rel="alternate" title="JSON Feed" type="application/json" href="/feed.json">
            </head></html>"#,
        ))
        .mount(&server)
        .await;
    Mock::given(path("/wp-json/wp/v2/posts/2"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            r#"{"id":2,"title":{"rendered":"Post"}}"#,
            "application/json",
        ))
        .mount(&server)
        .await;
    Mock::given(path("/feed.json"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            r#"{"version":"https://jsonfeed.org/version/1.1","title":"Blog","items":[]}"#,
            "application/json",
        ))
        .mount(&server)
        .await;
    let found = discover(&fetcher(), &format!("{}/post/", server.uri()))
        .await
        .unwrap();
    let got: Vec<(String, Option<String>)> = found.into_iter().map(|c| (c.url, c.title)).collect();
    assert_eq!(
        got,
        vec![
            (format!("{}/feed/", server.uri()), Some("Blog Feed".into())),
            (
                format!("{}/feed.json", server.uri()),
                Some("JSON Feed".into())
            ),
        ]
    );
}

/// A page in another charset than UTF-8 (a Japanese site in Shift_JIS)
/// gives its feeds' titles readably, from the header or a `<meta>`.
#[tokio::test]
async fn discovery_reads_the_pages_charset() {
    let server = MockServer::start().await;
    let page = |meta: &str| {
        let html = format!(
            r#"<html><head>{meta}<title>日本語のブログ</title>
            <link rel="alternate" type="application/rss+xml" title="新着記事" href="/rss.xml">
            <link rel="alternate" type="application/atom+xml" href="/atom.xml"></head></html>"#
        );
        encoding_rs::SHIFT_JIS.encode(&html).0.into_owned()
    };
    Mock::given(path("/meta"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_raw(page(r#"<meta charset="Shift_JIS">"#), "text/html"),
        )
        .mount(&server)
        .await;
    Mock::given(path("/header"))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw(page(""), "text/html; charset=Shift_JIS"),
        )
        .mount(&server)
        .await;
    for p in ["meta", "header"] {
        let found = discover(&fetcher(), &format!("{}/{p}", server.uri()))
            .await
            .unwrap();
        let titles: Vec<Option<&str>> = found.iter().map(|c| c.title.as_deref()).collect();
        assert_eq!(
            titles,
            vec![Some("新着記事"), Some("日本語のブログ")],
            "{p}"
        );
    }
}

#[tokio::test]
async fn discovery_probes_common_paths() {
    let server = MockServer::start().await;
    Mock::given(path("/rss.xml"))
        .respond_with(ResponseTemplate::new(200).set_body_string(rss(&[])))
        .mount(&server)
        .await;
    Mock::given(path("/"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string("<html><head><title>No links</title></head></html>"),
        )
        .mount(&server)
        .await;
    let found = discover(&fetcher(), &server.uri()).await.unwrap();
    assert_eq!(
        found.iter().map(|c| c.url.clone()).collect::<Vec<_>>(),
        vec![format!("{}/rss.xml", server.uri())]
    );
    assert_eq!(found[0].title.as_deref(), Some("No links"));
}

#[tokio::test]
async fn a_feed_url_discovers_itself() {
    let server = MockServer::start().await;
    Mock::given(path("/feed"))
        .respond_with(ResponseTemplate::new(200).set_body_string(rss(&[("1", "One")])))
        .mount(&server)
        .await;
    let url = format!("{}/feed", server.uri());
    let found = discover(&fetcher(), &url).await.unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].url, url);
}

#[tokio::test]
async fn popular_sites_map_to_feeds_and_explain_refusals() {
    let server = MockServer::start().await;
    // The instance refuses X (like the public one does) but serves Threads.
    Mock::given(method("GET"))
        .and(path("/twitter/user/NASA"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/threads/zuck"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "application/rss+xml")
                .set_body_string(rss(&[("t1", "Post")])),
        )
        .mount(&server)
        .await;
    let hub = RsshubSettings {
        url: server.uri(),
        ..Default::default()
    };
    let f = fetcher();

    // Discovery offers the route instead of scraping the sign-in wall.
    let found = discover_input(&f, "https://x.com/NASA", Some(&hub))
        .await
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].url, "rsshub://twitter/user/NASA");

    let err = fetch_feed(&f, "https://x.com/NASA", Some(&hub))
        .await
        .unwrap_err();
    assert!(matches!(err, SourceError::Rsshub(_)));
    let err = err.to_string();
    assert!(err.contains("X credentials"), "{err}");
    assert!(err.contains("404"), "{err}");

    // A working route fetches, and is stored by route.
    let feed = fetch_feed(&f, "https://www.threads.net/@zuck", Some(&hub))
        .await
        .unwrap();
    assert_eq!(feed.input.stored_url(), "rsshub://threads/zuck");
    assert_eq!(feed.parsed.entries.len(), 1);

    let err = discover_input(&f, "https://www.facebook.com/nasa", Some(&hub))
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("Facebook can't be followed"), "{err}");

    // The shorthand itself is offered as is, titled with its URL.
    let found = discover_input(&f, "rsshub://threads/zuck", Some(&hub))
        .await
        .unwrap();
    assert_eq!(found[0].url, "rsshub://threads/zuck");
    assert_eq!(
        found[0].title,
        Some(format!("{}/threads/zuck", server.uri()))
    );
}

#[tokio::test]
async fn rsshub_falls_back_and_sends_keys() {
    let primary = MockServer::start().await;
    let fallback = MockServer::start().await;
    Mock::given(path("/github/x"))
        .respond_with(ResponseTemplate::new(503))
        .expect(1)
        .mount(&primary)
        .await;
    Mock::given(path("/github/x"))
        .and(query_param("key", "k 2"))
        .respond_with(ResponseTemplate::new(200).set_body_string(rss(&[("1", "One")])))
        .expect(1)
        .mount(&fallback)
        .await;
    let hub = RsshubSettings {
        url: primary.uri(),
        key: Some("k1".into()),
        fallbacks: vec![RsshubInstance {
            url: fallback.uri(),
            key: Some("k 2".into()),
        }],
    };
    let feed = fetch_feed(&fetcher(), "rsshub://github/x", Some(&hub))
        .await
        .unwrap();
    assert_eq!(feed.parsed.title.as_deref(), Some("Mock"));
    // The resolved URL is for display: no key in it.
    assert_eq!(feed.input.url, format!("{}/github/x", primary.uri()));
}

/// An address pasted from an instance is its route (lu-1z4): the configured
/// instances serve it in turn, with their own keys, the query kept.
#[tokio::test]
async fn instance_addresses_use_the_configured_instances() {
    let primary = MockServer::start().await;
    let fallback = MockServer::start().await;
    // Once as the primary instance, once as a plain address.
    Mock::given(path("/hub/github/x"))
        .respond_with(ResponseTemplate::new(503))
        .expect(2)
        .mount(&primary)
        .await;
    Mock::given(path("/github/x"))
        .and(query_param("limit", "2"))
        .and(query_param("key", "k2"))
        .respond_with(ResponseTemplate::new(200).set_body_string(rss(&[("1", "One")])))
        .expect(1)
        .mount(&fallback)
        .await;
    let hub = RsshubSettings {
        url: format!("{}/hub", primary.uri()),
        key: None,
        fallbacks: vec![RsshubInstance {
            url: fallback.uri(),
            key: Some("k2".into()),
        }],
    };
    let f = fetcher();
    let pasted = format!("{}/hub/github/x?limit=2&key=old", primary.uri());
    let found = discover_input(&f, &pasted, Some(&hub)).await.unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].url, "rsshub://github/x?limit=2");
    let feed = fetch_feed(&f, &pasted, Some(&hub)).await.unwrap();
    assert_eq!(feed.input.stored_url(), "rsshub://github/x?limit=2");
    assert_eq!(feed.parsed.entries.len(), 1);

    // Without an instance, the address is a plain feed address.
    let err = fetch_feed(&f, &pasted, None).await.unwrap_err();
    assert!(matches!(err, SourceError::Fetch(_)), "{err:?}");
}

#[tokio::test]
async fn rsshub_instances_on_the_private_network_stay_reachable() {
    let server = MockServer::start().await;
    Mock::given(path("/a/b"))
        .respond_with(ResponseTemplate::new(200).set_body_string(rss(&[])))
        .mount(&server)
        .await;
    // No operator allowance at all: only the admin's RSSHub instance.
    let guard = Guard::new(PrivateNetworks::Block, [""; 0]);
    let f = Fetcher::new(&FetchSettings::default(), guard.clone()).unwrap();
    let hub = RsshubSettings {
        url: server.uri(),
        ..Default::default()
    };
    assert!(fetch_feed(&f, "rsshub://a/b", Some(&hub)).await.is_err());
    guard.set_rsshub_instances(hub.instance_urls());
    assert!(fetch_feed(&f, "rsshub://a/b", Some(&hub)).await.is_ok());
}

#[tokio::test]
async fn catalogue_download() {
    let server = MockServer::start().await;
    Mock::given(path("/api/namespace"))
        .and(query_param("key", "k"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"github": {"name": "GitHub", "routes": {"/issue/:user": {"path": "/issue/:user", "name": "Issues"}}}}"#,
        ))
        .mount(&server)
        .await;
    let hub = RsshubSettings {
        url: server.uri(),
        key: Some("k".into()),
        fallbacks: vec![],
    };
    let routes = rsshub::fetch_catalogue(&fetcher(), &hub).await.unwrap();
    assert_eq!(routes.len(), 1);
    assert_eq!(routes[0].path, "/github/issue/:user");

    let missing = RsshubSettings {
        url: format!("{}/nowhere", server.uri()),
        ..Default::default()
    };
    let err = rsshub::fetch_catalogue(&fetcher(), &missing)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("404"), "{err}");
}

#[tokio::test]
async fn opml_download() {
    let server = MockServer::start().await;
    Mock::given(path("/subs.opml"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"<opml version="2.0"><body><outline xmlUrl="https://a.example/rss"/></body></opml>"#,
        ))
        .mount(&server)
        .await;
    Mock::given(path("/latin1.opml"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            encoding_rs::WINDOWS_1252
                .encode(r#"<opml version="2.0"><body><outline text="Café" xmlUrl="https://a.example/rss"/></body></opml>"#)
                .0
                .into_owned(),
            "text/x-opml; charset=iso-8859-1",
        ))
        .mount(&server)
        .await;
    Mock::given(path("/page"))
        .respond_with(ResponseTemplate::new(200).set_body_string("<html></html>"))
        .mount(&server)
        .await;
    let f = fetcher();
    let text = opml::fetch_opml(&f, &format!("{}/subs.opml", server.uri()))
        .await
        .unwrap();
    assert_eq!(opml::parse(&text).unwrap().feed_count(), 1);
    let text = opml::fetch_opml(&f, &format!("{}/latin1.opml", server.uri()))
        .await
        .unwrap();
    assert_eq!(
        opml::parse(&text).unwrap().feeds()[0].title.as_deref(),
        Some("Café")
    );
    let err = opml::fetch_opml(&f, &format!("{}/page", server.uri()))
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("doesn't serve an OPML file"),
        "{err}"
    );
    assert!(
        opml::fetch_opml(&f, "ftp://x.example/a.opml")
            .await
            .is_err()
    );
}

/// RSSHub's error page says why: an account that doesn't exist is reported
/// as such (not as missing credentials), with RSSHub's words.
#[tokio::test]
async fn rsshub_explains_what_was_not_found() {
    let server = MockServer::start().await;
    let page = "<html><body><p class=\"message\">Error Message:<br/><code class=\"mt-2\">\
                NotFoundError: Instagram user @nobody_zz not foundThe route does not exist or has been deleted.\
                </code></p></body></html>";
    Mock::given(path("/instagram/user/nobody_zz"))
        .respond_with(
            ResponseTemplate::new(404)
                .insert_header("content-type", "text/html; charset=UTF-8")
                .set_body_string(page),
        )
        .mount(&server)
        .await;
    let hub = RsshubSettings {
        url: server.uri(),
        ..Default::default()
    };
    let err = fetch_feed(&fetcher(), "rsshub://instagram/user/nobody_zz", Some(&hub))
        .await
        .unwrap_err();
    let SourceError::Rsshub(f) = err else {
        panic!("{err:?}");
    };
    assert_eq!(f.kind, lumen_core::sites::RsshubFailureKind::NotFound);
    assert_eq!(f.detail, "Instagram user @nobody_zz not found");
    assert!(!f.message.contains("credentials"), "{f}");
}
