//! Fetching against a local mock server (no internet).
//!
//! The mock listens on 127.0.0.1, which the SSRF guard refuses. Tests don't
//! turn the guard off: they block private networks and allow only the
//! `127.0.0.1` literal by name, the way an operator allows one host.

use lumen_core::{
    FetchError, FetchOutcome, FetchSettings, Fetcher, Guard, PrivateNetworks, Validators,
    fulltext::fetch_article,
};
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{header, method, path},
};

/// Strict guard that lets the mock server through and nothing else private.
fn fetcher() -> Fetcher {
    let guard = Guard::new(PrivateNetworks::Block, ["127.0.0.1"]);
    Fetcher::new(&FetchSettings::default(), guard).unwrap()
}

fn rss() -> String {
    r#"<?xml version="1.0"?><rss version="2.0"><channel><title>Mock</title><link>https://site.test/</link><description>d</description><item><guid>a</guid><title>A</title></item></channel></rss>"#.into()
}

#[tokio::test]
async fn conditional_get_round_trip() {
    let server = MockServer::start().await;
    // Conditional request with the stored ETag → 304. Mounted first so it wins.
    Mock::given(method("GET"))
        .and(path("/feed.xml"))
        .and(header("if-none-match", "\"v1\""))
        .respond_with(ResponseTemplate::new(304).insert_header("cache-control", "max-age=60"))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/feed.xml"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("etag", "\"v1\"")
                .insert_header("last-modified", "Wed, 21 Oct 2015 07:28:00 GMT")
                .insert_header("cache-control", "public, max-age=600")
                .set_body_raw(rss(), "application/rss+xml"),
        )
        .expect(1)
        .mount(&server)
        .await;

    let f = fetcher();
    let url = format!("{}/feed.xml", server.uri());
    let FetchOutcome::Fetched(first) = f.fetch(&url, &Validators::default()).await.unwrap() else {
        panic!("expected a body");
    };
    assert_eq!(first.body, rss().as_bytes());
    assert_eq!(first.final_url, url);
    assert_eq!(first.content_type.as_deref(), Some("application/rss+xml"));
    assert_eq!(first.max_age, Some(600));
    assert_eq!(first.moved_permanently_to, None);

    let again = f
        .fetch(
            &url,
            &Validators {
                etag: first.etag.clone(),
                last_modified: first.last_modified.clone(),
            },
        )
        .await
        .unwrap();
    // (wiremock's header matcher splits on commas, so check the date here.)
    let sent = server.received_requests().await.unwrap();
    assert_eq!(
        sent[1].headers.get("if-modified-since").unwrap(),
        "Wed, 21 Oct 2015 07:28:00 GMT"
    );
    assert!(matches!(
        again,
        FetchOutcome::NotModified { max_age: Some(60) }
    ));
}

#[tokio::test]
async fn permanent_redirects_are_reported_temporary_ones_are_not() {
    let server = MockServer::start().await;
    Mock::given(path("/new.xml"))
        .respond_with(ResponseTemplate::new(200).set_body_string(rss()))
        .mount(&server)
        .await;
    Mock::given(path("/temp.xml"))
        .respond_with(ResponseTemplate::new(302).insert_header("location", "/new.xml"))
        .mount(&server)
        .await;
    Mock::given(path("/old.xml"))
        .respond_with(ResponseTemplate::new(301).insert_header("location", "/new.xml"))
        .mount(&server)
        .await;
    Mock::given(path("/chain.xml"))
        .respond_with(ResponseTemplate::new(308).insert_header("location", "/temp.xml"))
        .mount(&server)
        .await;

    let f = fetcher();
    let new = format!("{}/new.xml", server.uri());
    let get = |p: &str| {
        let f = f.clone();
        let url = format!("{}{p}", server.uri());
        async move {
            match f.fetch(&url, &Validators::default()).await.unwrap() {
                FetchOutcome::Fetched(x) => x,
                FetchOutcome::NotModified { .. } => panic!("unexpected 304"),
            }
        }
    };
    let temp = get("/temp.xml").await;
    assert_eq!(temp.final_url, new);
    assert_eq!(temp.moved_permanently_to, None);
    let old = get("/old.xml").await;
    assert_eq!(old.moved_permanently_to.as_deref(), Some(new.as_str()));
    // A permanent hop followed by a temporary one is not a move.
    assert_eq!(get("/chain.xml").await.moved_permanently_to, None);
}

#[tokio::test]
async fn errors_carry_status_and_retry_after() {
    let server = MockServer::start().await;
    Mock::given(path("/f"))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "7200"))
        .mount(&server)
        .await;
    let err = fetcher()
        .fetch(&format!("{}/f", server.uri()), &Validators::default())
        .await
        .unwrap_err();
    assert_eq!(err.to_string(), "HTTP 429 Too Many Requests");
    assert!(matches!(
        err,
        FetchError::Status {
            retry_after: Some(7200),
            ..
        }
    ));
}

#[tokio::test]
async fn bodies_over_the_limit_are_refused() {
    let server = MockServer::start().await;
    Mock::given(path("/big"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![b'x'; 2 * 1024 * 1024 + 1]))
        .mount(&server)
        .await;
    let url = format!("{}/big", server.uri());
    let err = fetcher()
        .get(&url, 2 * 1024 * 1024, None)
        .await
        .unwrap_err();
    assert!(matches!(err, FetchError::TooLarge { limit_mb: 2 }), "{err}");
    assert!(fetcher().get(&url, 3 * 1024 * 1024, None).await.is_ok());
}

#[tokio::test]
async fn too_many_redirects() {
    let server = MockServer::start().await;
    Mock::given(path("/loop"))
        .respond_with(ResponseTemplate::new(302).insert_header("location", "/loop"))
        .mount(&server)
        .await;
    let err = fetcher()
        .fetch(&format!("{}/loop", server.uri()), &Validators::default())
        .await
        .unwrap_err();
    assert!(matches!(err, FetchError::TooManyRedirects), "{err}");
}

#[tokio::test]
async fn the_guard_refuses_loopback_unless_allowed() {
    let server = MockServer::start().await;
    Mock::given(path("/f"))
        .respond_with(ResponseTemplate::new(200).set_body_string(rss()))
        .expect(0)
        .mount(&server)
        .await;
    let strict = Fetcher::new(
        &FetchSettings::default(),
        Guard::new(PrivateNetworks::Block, [""; 0]),
    )
    .unwrap();
    let err = strict
        .fetch(&format!("{}/f", server.uri()), &Validators::default())
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("doesn't connect to 127.0.0.1"),
        "{err}"
    );

    // Automatic mode blocks until the server says there is a single account.
    let auto = Fetcher::new(
        &FetchSettings::default(),
        Guard::new(PrivateNetworks::Auto, [""; 0]),
    )
    .unwrap();
    assert!(
        auto.fetch(&format!("{}/f", server.uri()), &Validators::default())
            .await
            .is_err()
    );

    // A name that resolves to loopback is dropped by the resolver, even when
    // the 127.0.0.1 literal is allowed.
    let port = server.address().port();
    let err = fetcher()
        .fetch(
            &format!("http://localhost:{port}/f"),
            &Validators::default(),
        )
        .await
        .unwrap_err();
    assert!(err.to_string().contains("refused address"), "{err}");
}

#[tokio::test]
async fn redirects_to_refused_addresses_or_schemes_fail() {
    let server = MockServer::start().await;
    Mock::given(path("/meta"))
        .respond_with(
            ResponseTemplate::new(302).insert_header("location", "http://169.254.169.254/latest"),
        )
        .mount(&server)
        .await;
    Mock::given(path("/lan"))
        .respond_with(ResponseTemplate::new(301).insert_header("location", "http://10.0.0.1/"))
        .mount(&server)
        .await;
    Mock::given(path("/file"))
        .respond_with(ResponseTemplate::new(302).insert_header("location", "file:///etc/passwd"))
        .mount(&server)
        .await;
    let f = fetcher();
    for (p, msg) in [
        ("/meta", "doesn't connect to 169.254.169.254"),
        ("/lan", "doesn't connect to 10.0.0.1"),
        ("/file", "unsupported URL scheme: file"),
    ] {
        let err = f
            .fetch(&format!("{}{p}", server.uri()), &Validators::default())
            .await
            .unwrap_err();
        assert!(err.to_string().contains(msg), "{p}: {err}");
    }
    let err = f
        .fetch("file:///etc/passwd", &Validators::default())
        .await
        .unwrap_err();
    assert!(err.to_string().contains("unsupported URL scheme"), "{err}");
}

#[tokio::test]
async fn reconfigure_reaches_every_clone() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/ua"))
        .and(header("user-agent", "Custom Reader/2"))
        .respond_with(ResponseTemplate::new(200).set_body_string("custom"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/ua"))
        .respond_with(ResponseTemplate::new(200).set_body_string("default"))
        .mount(&server)
        .await;
    let f = fetcher();
    let clone = f.clone();
    let url = format!("{}/ua", server.uri());
    assert_eq!(f.get(&url, 1024, None).await.unwrap().body, "default");
    f.reconfigure(&FetchSettings {
        user_agent: Some("Custom Reader/2".into()),
        ..FetchSettings::default()
    })
    .unwrap();
    assert_eq!(clone.get(&url, 1024, None).await.unwrap().body, "custom");
    // The guard still applies after a rebuild.
    assert!(clone.get("http://10.0.0.1/x", 1024, None).await.is_err());
    // A bad setting is refused and the working client stays.
    assert!(
        f.reconfigure(&FetchSettings {
            proxy: Some("not a proxy url".into()),
            ..FetchSettings::default()
        })
        .is_err()
    );
    assert_eq!(f.get(&url, 1024, None).await.unwrap().body, "custom");
}

/// A Shift_JIS article page; `meta` adds `<meta charset="Shift_JIS">`.
fn shift_jis_page(meta: bool) -> Vec<u8> {
    let para = "フィードを読めば、何をいつ追うかを自分で決められます。".repeat(4);
    let head = if meta {
        r#"<meta charset="Shift_JIS">"#
    } else {
        ""
    };
    let html = format!(
        "<html><head>{head}<title>記事</title></head><body><article><h1>記事</h1>\
         <p>{para}</p><p>{para}</p><p>{para}</p></article></body></html>"
    );
    encoding_rs::SHIFT_JIS.encode(&html).0.into_owned()
}

#[tokio::test]
async fn full_text_reads_the_pages_charset() {
    let server = MockServer::start().await;
    Mock::given(path("/meta"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(shift_jis_page(true), "text/html"))
        .mount(&server)
        .await;
    Mock::given(path("/header"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_raw(shift_jis_page(false), "text/html; charset=Shift_JIS"),
        )
        .mount(&server)
        .await;
    for page in ["meta", "header"] {
        let article = fetch_article(
            &fetcher(),
            &format!("{}/{page}", server.uri()),
            1024 * 1024,
            std::time::Duration::from_secs(5),
        )
        .await
        .unwrap()
        .unwrap_or_else(|| panic!("{page}: no article"));
        assert!(article.contains("自分で決められます"), "{page}: {article}");
        assert!(!article.contains('\u{fffd}'), "{page}: {article}");
    }
}

/// A response of a type the caller doesn't want is refused on its headers:
/// its body is never read (this one never ends).
#[tokio::test]
async fn unwanted_types_are_refused_before_the_body() {
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut conn, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let _ = conn.read(&mut buf).await;
                let head = if buf.starts_with(b"GET /image") {
                    "image/png"
                } else {
                    "text/html"
                };
                let head = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: {head}\r\ncontent-length: 1000000\r\n\r\n"
                );
                let _ = conn.write_all(head.as_bytes()).await;
                tokio::time::sleep(Duration::from_secs(30)).await;
            });
        }
    });
    let image = |t: &str| t.starts_with("image/");
    let started = std::time::Instant::now();
    let r = fetcher()
        .get_of_type(
            &format!("http://{addr}/page"),
            2 * 1024 * 1024,
            Some(Duration::from_secs(5)),
            image,
        )
        .await;
    assert!(
        matches!(&r, Err(FetchError::UnwantedType { content_type: Some(t) }) if t == "text/html"),
        "{r:?}"
    );
    assert!(started.elapsed() < Duration::from_secs(2));
    // A wanted type is read as usual (and this body never comes).
    let r = fetcher()
        .get_of_type(
            &format!("http://{addr}/image"),
            2 * 1024 * 1024,
            Some(Duration::from_millis(500)),
            image,
        )
        .await;
    assert!(matches!(r, Err(FetchError::Request(_))), "{r:?}");
}
