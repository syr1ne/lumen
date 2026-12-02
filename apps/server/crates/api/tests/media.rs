//! Full text, transcripts and the image proxy, against mock origin servers.

use std::sync::Arc;

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
};
use http_body_util::BodyExt;
use lumen_api::{ApiConfig, AppState, events::Events, router};
use lumen_core::{FetchSettings, Fetcher, Guard, PrivateNetworks};
use lumen_store::{NewEntry, NewSubscription, NewUser, Store};
use serde_json::{Value, json};
use tokio::sync::Notify;
use tower::ServiceExt;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{method, path},
};

struct Env {
    app: Router,
    store: Store,
    token: String,
    user: i64,
    feed: i64,
}

async fn env(pool: sqlx::PgPool) -> Env {
    let store = Store::from_pool(pool);
    let guard = Guard::new(PrivateNetworks::Block, ["127.0.0.1"]);
    let fetcher = Fetcher::new(&FetchSettings::default(), guard.clone()).unwrap();
    let state = AppState::new(
        store.clone(),
        ApiConfig::default(),
        fetcher,
        guard,
        Events::default(),
        Arc::new(Notify::new()),
    );
    let user = store
        .create_user(NewUser {
            email: "me@example.com".into(),
            name: String::new(),
            password_hash: "x".into(),
            invite_code_hash: None,
            first_only: false,
        })
        .await
        .unwrap();
    let (token, hash) = lumen_api::auth::new_token();
    store
        .create_session(
            user.id,
            &hash,
            lumen_store::SessionKind::Device,
            "t",
            None,
            None,
        )
        .await
        .unwrap();
    let feed = store
        .upsert_feed("https://feeds.example/feed")
        .await
        .unwrap();
    store
        .subscribe(user.id, feed.id, &NewSubscription::default())
        .await
        .unwrap();
    Env {
        app: router(state),
        store,
        token,
        user: user.id,
        feed: feed.id,
    }
}

impl Env {
    async fn entry(&self, url: &str, attachments: Value) -> i64 {
        let item = NewEntry {
            guid: url.into(),
            dedupe_hash: url.into(),
            url: Some(url.into()),
            title: Some("Episode".into()),
            content_html: Some("<p>Teaser</p>".into()),
            attachments,
            ..Default::default()
        };
        self.store.insert_entries(self.feed, &[item]).await.unwrap()[0]
    }

    async fn send(&self, method: &str, uri: &str) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
        let req = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {}", self.token))
            .body(Body::empty())
            .unwrap();
        let resp = self.app.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let headers = resp.headers().clone();
        let body = resp
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec();
        (status, headers, body)
    }
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn full_text_is_fetched_once_and_shared(pool: sqlx::PgPool) {
    let e = env(pool).await;
    let origin = MockServer::start().await;
    let para = "Reading feeds keeps you in charge of what you follow and when. ";
    Mock::given(path("/post"))
        .respond_with(ResponseTemplate::new(200).insert_header("content-type", "text/html").set_body_string(format!(
            "<html><body><nav>Menu</nav><article><h1>Post</h1><p>{}</p><p>{}</p><script>x()</script></article></body></html>",
            para.repeat(4),
            para.repeat(3)
        )))
        .expect(1)
        .mount(&origin)
        .await;
    let id = e.entry(&format!("{}/post", origin.uri()), json!([])).await;

    let (status, _, body) = e
        .send("POST", &format!("/api/v1/entries/{id}/fulltext"))
        .await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    let entry: Value = serde_json::from_slice(&body).unwrap();
    let full = entry["content_full"].as_str().unwrap();
    assert!(full.contains("in charge of what you follow"));
    assert!(!full.contains("x()"));
    // Cached on the entry: the second call doesn't fetch again (expect(1)).
    let (status, _, _) = e
        .send("POST", &format!("/api/v1/entries/{id}/fulltext"))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        e.store
            .entry(e.user, id)
            .await
            .unwrap()
            .content_full
            .is_some()
    );
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn full_text_refuses_private_addresses(pool: sqlx::PgPool) {
    let e = env(pool).await;
    let id = e.entry("http://10.0.0.5/post", json!([])).await;
    let (status, _, body) = e
        .send("POST", &format!("/api/v1/entries/{id}/fulltext"))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(String::from_utf8_lossy(&body).contains("fetch_failed"));
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn transcripts_are_parsed(pool: sqlx::PgPool) {
    let e = env(pool).await;
    let origin = MockServer::start().await;
    Mock::given(path("/t.vtt"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/plain")
                .set_body_string(
                    "WEBVTT\n\n00:00:01.000 --> 00:00:03.000\n<v Ana>Welcome to the show.\n",
                ),
        )
        .mount(&origin)
        .await;
    let with = e
        .entry(
            "https://pod.example/1",
            json!([{"url": format!("{}/t.vtt", origin.uri()), "mime": "text/vtt", "rel": "transcript"}]),
        )
        .await;
    let (status, _, body) = e
        .send("GET", &format!("/api/v1/entries/{with}/transcript"))
        .await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    let t: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(t["cues"][0]["speaker"], "Ana");
    assert_eq!(t["cues"][0]["start"], 1.0);

    let without = e.entry("https://pod.example/2", json!([])).await;
    let (status, _, _) = e
        .send("GET", &format!("/api/v1/entries/{without}/transcript"))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// "Привет, мир." in windows-1251.
const PRIVET_1251: &[u8] = b"\xcf\xf0\xe8\xe2\xe5\xf2, \xec\xe8\xf0.";

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn full_text_and_transcripts_read_their_charset(pool: sqlx::PgPool) {
    let e = env(pool).await;
    let origin = MockServer::start().await;
    // The page declares its charset in a <meta> only.
    let mut page = b"<html><head><meta http-equiv=\"Content-Type\" content=\"text/html; charset=windows-1251\"></head><body><article>".to_vec();
    for _ in 0..3 {
        page.extend_from_slice(b"<p>");
        for _ in 0..8 {
            page.extend_from_slice(PRIVET_1251);
            page.push(b' ');
        }
        page.extend_from_slice(b"</p>");
    }
    page.extend_from_slice(b"</article></body></html>");
    Mock::given(path("/post"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(page, "text/html"))
        .mount(&origin)
        .await;
    // The transcript in the Content-Type header only.
    let mut srt = b"1\n00:00:01,000 --> 00:00:03,000\n".to_vec();
    srt.extend_from_slice(PRIVET_1251);
    srt.push(b'\n');
    Mock::given(path("/t.srt"))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw(srt, "application/srt; charset=windows-1251"),
        )
        .mount(&origin)
        .await;
    let id = e
        .entry(
            &format!("{}/post", origin.uri()),
            json!([{"url": format!("{}/t.srt", origin.uri()), "rel": "transcript"}]),
        )
        .await;

    let (status, _, body) = e
        .send("POST", &format!("/api/v1/entries/{id}/fulltext"))
        .await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    let entry: Value = serde_json::from_slice(&body).unwrap();
    let full = entry["content_full"].as_str().unwrap();
    assert!(full.contains("Привет, мир."), "{full}");

    let (status, _, body) = e
        .send("GET", &format!("/api/v1/entries/{id}/transcript"))
        .await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    let t: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(t["cues"][0]["text"], "Привет, мир.");
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn image_proxy_passes_raster_images_only(pool: sqlx::PgPool) {
    let e = env(pool).await;
    let origin = MockServer::start().await;
    let png: &[u8] = b"\x89PNG\r\n\x1a\nfake";
    Mock::given(method("GET"))
        .and(path("/a.png"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/png")
                .set_body_bytes(png),
        )
        .mount(&origin)
        .await;
    Mock::given(path("/a.svg"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/svg+xml")
                .set_body_string("<svg onload=\"alert(1)\"/>"),
        )
        .mount(&origin)
        .await;
    let q = |p: &str| format!("/api/v1/proxy/image?url={}{p}", origin.uri());

    let (status, headers, body) = e.send("GET", &q("/a.png")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "image/png");
    assert!(
        headers[header::CACHE_CONTROL]
            .to_str()
            .unwrap()
            .starts_with("private")
    );
    assert!(
        headers[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap()
            .contains("sandbox")
    );
    assert_eq!(body, png);

    let (status, _, _) = e.send("GET", &q("/a.svg")).await;
    assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    let (status, _, _) = e
        .send(
            "GET",
            "/api/v1/proxy/image?url=http://169.254.169.254/latest",
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, _, _) = e
        .send("GET", "/api/v1/proxy/image?url=file:///etc/passwd")
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // Signed-in only.
    let req = Request::builder()
        .uri(q("/a.png"))
        .body(Body::empty())
        .unwrap();
    let resp = e.app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

/// A photo-like JPEG, `w` × `h`.
fn jpeg(w: u32, h: u32) -> Vec<u8> {
    use image::{ImageEncoder, Rgb, RgbImage, codecs::jpeg::JpegEncoder};
    let img = RgbImage::from_fn(w, h, |x, y| {
        Rgb([(x % 251) as u8, (y % 241) as u8, ((x ^ y) % 256) as u8])
    });
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, 95)
        .write_image(img.as_raw(), w, h, image::ExtendedColorType::Rgb8)
        .unwrap();
    out
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn image_proxy_makes_thumbnails(pool: sqlx::PgPool) {
    let e = env(pool).await;
    let origin = MockServer::start().await;
    let photo = jpeg(1600, 1200);
    Mock::given(path("/photo.jpg"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(photo.clone(), "image/jpeg"))
        .mount(&origin)
        .await;
    let png: &[u8] = b"\x89PNG\r\n\x1a\nfake";
    Mock::given(path("/a.png"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(png.to_vec(), "image/png"))
        .mount(&origin)
        .await;
    Mock::given(path("/a.svg"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(b"<svg/>".to_vec(), "image/svg+xml"))
        .mount(&origin)
        .await;
    let q = |p: &str, w: &str| format!("/api/v1/proxy/image?url={}{p}&w={w}", origin.uri());

    // Rounded up to 320 pixels, as JPEG, cacheable for good.
    let (status, headers, body) = e.send("GET", &q("/photo.jpg", "300")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "image/jpeg");
    assert_eq!(
        headers[header::CACHE_CONTROL],
        "private, max-age=31536000, immutable"
    );
    assert!(body.len() < photo.len() / 4, "{} bytes", body.len());
    let img = image::load_from_memory(&body).unwrap();
    assert_eq!((img.width(), img.height()), (320, 240));

    // Grid widths round up to at most 1280.
    let (status, _, body) = e.send("GET", &q("/photo.jpg", "1000")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(image::load_from_memory(&body).unwrap().width(), 1280);
    // Larger ones are the lightbox's (up to 3840), never upscaled: this
    // photo comes as it is.
    let (status, _, body) = e.send("GET", &q("/photo.jpg", "5000")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, photo);

    // Not decodable: passed through. SVG: refused before any decoding.
    let (status, headers, body) = e.send("GET", &q("/a.png", "320")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "image/png");
    assert_eq!(body, png);
    let (status, _, _) = e.send("GET", &q("/a.svg", "320")).await;
    assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    let (status, _, _) = e
        .send(
            "GET",
            "/api/v1/proxy/image?url=http://169.254.169.254/latest&w=320",
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // Without a width (or with a download), the original path.
    let (_, headers, body) = e.send("GET", &q("/photo.jpg", "0")).await;
    assert_eq!(headers[header::CACHE_CONTROL], "private, max-age=86400");
    assert_eq!(body, photo);
}

/// The proxy answers with its own spelling of the image type (never the
/// host's parameters), forbids sniffing, and refuses absurdly long
/// addresses before fetching anything.
#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn image_proxy_sends_its_own_headers(pool: sqlx::PgPool) {
    let e = env(pool).await;
    let origin = MockServer::start().await;
    let png: &[u8] = b"\x89PNG\r\n\x1a\nfake";
    Mock::given(path("/b.png"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "IMAGE/PNG; charset=binary; x=\"<y>\"")
                .set_body_bytes(png),
        )
        .expect(1)
        .mount(&origin)
        .await;
    let uri = format!("/api/v1/proxy/image?url={}/b.png", origin.uri());
    let (status, headers, body) = e.send("GET", &uri).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "image/png");
    assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    assert_eq!(body, png);

    let long = format!(
        "/api/v1/proxy/image?url=https://x.example/{}",
        "a".repeat(lumen_api::media::MAX_IMAGE_URL)
    );
    let (status, _, body) = e.send("GET", &long).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let body: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(body["error"], "invalid");
}
