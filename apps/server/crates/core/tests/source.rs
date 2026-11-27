//! Discovery, RSSHub routes and downloads against a local mock server.
//!
//! The mock listens on 127.0.0.1. Tests keep private networks blocked and
//! allow only that literal, the way an operator allows one host.

use lumen_core::{
    FetchSettings, Fetcher, Guard, PrivateNetworks, RsshubSettings, Validators, discover::discover,
    discover_input, rsshub,
};
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{method, path},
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
    let found = discover_input(&f, "https://x.com/NASA", &hub)
        .await
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].url, "rsshub://twitter/user/NASA");

    let err = discover_input(&f, "https://www.facebook.com/nasa", &hub)
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("Facebook can't be followed"), "{err}");

    // The shorthand itself is offered as is, titled with its URL.
    let found = discover_input(&f, "rsshub://threads/zuck", &hub)
        .await
        .unwrap();
    assert_eq!(found[0].url, "rsshub://threads/zuck");
    assert_eq!(
        found[0].title,
        Some(format!("{}/threads/zuck", server.uri()))
    );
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
    let url = rsshub::route_url(&hub.url, "a/b");
    assert!(f.fetch(&url, &Validators::default()).await.is_err());
    guard.set_rsshub_instances(hub.instance_urls());
    assert!(f.fetch(&url, &Validators::default()).await.is_ok());
}
