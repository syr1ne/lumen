//! The `lumen-image:` scheme: pictures through the server's image proxy.
//!
//! `<img>` loads from the page carry neither a cookie nor the device token,
//! so the server's `/api/v1/proxy/image` (signed-in only) is out of their
//! reach, and `api_request` only carries text. The page points pictures at
//! `lumen-image://localhost/?url=…&w=…` instead (`http://lumen-image.localhost/…`
//! on Windows; Tauri hands the handler the first form on every platform)
//! and this module fetches the proxy with the token:
//!
//! - Only `url` (http or https, at most 2048 characters) and `w` (digits)
//!   are read, and the proxy's query is rebuilt from them: the page can't
//!   pick the path, other parameters or headers. Requests only ever go to
//!   the configured server, which fetches the picture behind its SSRF guard.
//! - Only `image/*` answers come back (never SVG), with the server's status
//!   and `Cache-Control`; anything else is a 415.
//! - At most [`MAX_IN_FLIGHT`] at a time, so a grid of tiles doesn't flood
//!   the server.
//! - A 401 is passed on as it is: signing out is `api_request`'s business.
//! - Only the bundled page may use it: every address carries `k`, a key
//!   made at each launch that the page gets over IPC (`desktop_state`),
//!   which frames don't have. Nothing in the request itself tells the page
//!   from a frame inside it (lu-c21): Tauri names the requesting web view
//!   (the main one for both); an `<img>` load sends no `Origin`, and a frame
//!   can drop its `Referer`. Without the key, a framed page (an embed)
//!   could have the shell fetch through the proxy with the token. The key
//!   never leaves the shell: the proxy's query is rebuilt without it.
//!
//! The lightbox's Download button (`save_image`) gets a picture's original
//! the same way: an address checked as above, the proxy's `download` answer
//! with the token, raster images only and at most [`files::MAX_IMAGE`].

use tauri::http::{self, HeaderValue, Method, Response, StatusCode, header};
use tokio::sync::Semaphore;

use crate::{connection::Connection, files};

/// The scheme's name (`tauri.conf.json`'s `img-src` lists it).
pub const SCHEME: &str = "lumen-image";

/// The host the scheme has on Windows, where WebView2 needs http(s).
const WINDOWS_HOST: &str = "lumen-image.localhost";

/// Longest picture address passed on.
pub const MAX_URL: usize = 2048;

/// Proxy requests in flight at once; the rest wait their turn.
pub const MAX_IN_FLIGHT: usize = 8;

/// Largest picture passed to the page (the server stops at 12 MB).
const MAX_BODY: usize = 16 * 1024 * 1024;

/// The most digits a width may have.
const MAX_WIDTH_DIGITS: usize = 5;

/// A new key for the page's `lumen-image:` addresses: 128 random bits, as
/// hex. Made once per launch; only the bundled page gets it.
pub fn new_key() -> String {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).expect("the OS has random numbers");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Does the address carry the page's key (`k`, exactly once)?
fn has_key(uri: &http::Uri, key: &str) -> bool {
    let mut found = None;
    for (name, value) in url::form_urlencoded::parse(uri.query().unwrap_or("").as_bytes()) {
        if name == "k" && found.replace(value).is_some() {
            return false;
        }
    }
    // Compared without stopping at the first difference.
    found.is_some_and(|k| {
        k.len() == key.len()
            && k.bytes()
                .zip(key.bytes())
                .fold(0u8, |diff, (a, b)| diff | (a ^ b))
                == 0
    })
}

/// What a picture address asks the proxy for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageRequest {
    url: url::Url,
    width: Option<u32>,
}

impl ImageRequest {
    /// Reads `url` and `w` from a `lumen-image:` address; every other
    /// parameter is ignored.
    pub fn parse(uri: &http::Uri) -> Result<Self, &'static str> {
        let ours = match (uri.scheme_str(), uri.host()) {
            (Some(SCHEME), Some("localhost")) => true,
            (Some("http" | "https"), Some(host)) => host == WINDOWS_HOST,
            _ => false,
        };
        if !ours || uri.port().is_some() {
            return Err("not a picture address");
        }
        if uri.path() != "/" {
            return Err("unknown path");
        }
        let (mut url, mut width) = (None, None);
        for (key, value) in url::form_urlencoded::parse(uri.query().unwrap_or("").as_bytes()) {
            let slot = match &*key {
                "url" => &mut url,
                "w" => &mut width,
                _ => continue,
            };
            if slot.replace(value).is_some() {
                return Err("a parameter appears twice");
            }
        }
        let url = picture_url(&url.ok_or("the picture's address is missing")?)?;
        let width = match width {
            None => None,
            Some(w) => {
                if w.is_empty()
                    || w.len() > MAX_WIDTH_DIGITS
                    || !w.bytes().all(|b| b.is_ascii_digit())
                {
                    return Err("the width must be a number");
                }
                Some(w.parse().map_err(|_| "the width must be a number")?)
            }
        };
        Ok(Self { url, width })
    }

    /// The proxy's path and query, rebuilt from the checked values only.
    pub fn proxy_path(&self) -> String {
        let mut query = url::form_urlencoded::Serializer::new(String::new());
        query.append_pair("url", self.url.as_str());
        if let Some(w) = self.width {
            query.append_pair("w", &w.to_string());
        }
        format!("/api/v1/proxy/image?{}", query.finish())
    }
}

/// A picture's address from the page: http or https, with a host, at most
/// [`MAX_URL`] characters.
pub fn picture_url(raw: &str) -> Result<url::Url, &'static str> {
    if raw.is_empty() {
        return Err("the picture's address is missing");
    }
    if raw.len() > MAX_URL {
        return Err("the picture's address is too long");
    }
    let url = url::Url::parse(raw).map_err(|_| "not a valid picture address")?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err("only http and https pictures load");
    }
    Ok(url)
}

/// The proxy's path for a picture's original as a file to save.
fn download_path(url: &url::Url) -> String {
    let mut query = url::form_urlencoded::Serializer::new(String::new());
    query.append_pair("url", url.as_str());
    query.append_pair("download", "true");
    format!("/api/v1/proxy/image?{}", query.finish())
}

/// A picture's original through the server's proxy with the device token,
/// for the Download button: raster images only (the type is checked again
/// from the bytes when saving), at most [`files::MAX_IMAGE`].
pub async fn fetch_original(conn: &Connection, url: &url::Url) -> Result<Vec<u8>, String> {
    let resp = conn.get_file(&download_path(url)).await?;
    let status = resp.status();
    if !status.is_success() {
        return Err(match status {
            StatusCode::UNSUPPORTED_MEDIA_TYPE => "that address isn't a picture".into(),
            StatusCode::UNPROCESSABLE_ENTITY => {
                "the server couldn't fetch the picture, or it is too large".into()
            }
            _ => format!("the server answered {status}"),
        });
    }
    let raster = resp
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(is_raster);
    if !raster {
        return Err("that address isn't a picture".into());
    }
    crate::connection::read_capped(resp, files::MAX_IMAGE)
        .await
        .map_err(|e| {
            if e.contains("too large") {
                "the picture is too large to save".into()
            } else {
                e
            }
        })
}

/// An answer with a short plain-text reason (or none).
fn plain(status: StatusCode, reason: &str) -> Response<Vec<u8>> {
    let mut resp = Response::new(reason.as_bytes().to_vec());
    *resp.status_mut() = status;
    if !reason.is_empty() {
        resp.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/plain; charset=utf-8"),
        );
    }
    resp
}

/// A picture type the page may get: raster images (SVG can carry scripts
/// and links; the server refuses it too).
fn is_raster(content_type: &str) -> bool {
    let essence = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    essence.len() > "image/".len() && essence.starts_with("image/") && essence != "image/svg+xml"
}

/// Answers one `lumen-image:` request: checks it carries the page's `key`
/// and asks for a picture, then loads the picture through the server's
/// proxy with the device token.
pub async fn serve(
    request: &http::Request<Vec<u8>>,
    key: &str,
    conn: Option<&Connection>,
    slots: &Semaphore,
) -> Response<Vec<u8>> {
    if request.method() != Method::GET {
        return plain(StatusCode::METHOD_NOT_ALLOWED, "");
    }
    if !has_key(request.uri(), key) {
        return plain(StatusCode::FORBIDDEN, "");
    }
    let image = match ImageRequest::parse(request.uri()) {
        Ok(image) => image,
        Err(reason) => return plain(StatusCode::BAD_REQUEST, reason),
    };
    load(&image, conn, slots).await
}

async fn load(
    image: &ImageRequest,
    conn: Option<&Connection>,
    slots: &Semaphore,
) -> Response<Vec<u8>> {
    let Some(conn) = conn else {
        return plain(StatusCode::UNAUTHORIZED, "connect to a Lumen server first");
    };
    if !conn.signed_in().await {
        return plain(StatusCode::UNAUTHORIZED, "sign in first");
    }
    let Ok(_slot) = slots.acquire().await else {
        return plain(StatusCode::SERVICE_UNAVAILABLE, "");
    };
    let resp = match conn.get(&image.proxy_path()).await {
        Ok(resp) => resp,
        Err(e) => {
            tracing::debug!(error = %e, "couldn't load a picture");
            return plain(StatusCode::BAD_GATEWAY, "couldn't reach the server");
        }
    };
    let status = resp.status();
    tracing::debug!(status = status.as_u16(), width = ?image.width, "picture");
    if !status.is_success() {
        // 401 (the token was revoked), 415 (not a raster image), 422, 502…
        return plain(status, "");
    }
    let content_type = resp
        .headers()
        .get(header::CONTENT_TYPE)
        .filter(|v| v.to_str().is_ok_and(is_raster))
        .cloned();
    let Some(content_type) = content_type else {
        return plain(StatusCode::UNSUPPORTED_MEDIA_TYPE, "");
    };
    let cache_control = resp.headers().get(header::CACHE_CONTROL).cloned();
    if resp.content_length().is_some_and(|n| n > MAX_BODY as u64) {
        return plain(StatusCode::BAD_GATEWAY, "the picture is too large");
    }
    let mut resp = resp;
    let mut body = Vec::new();
    loop {
        match resp.chunk().await {
            Ok(Some(chunk)) => {
                if body.len() + chunk.len() > MAX_BODY {
                    return plain(StatusCode::BAD_GATEWAY, "the picture is too large");
                }
                body.extend_from_slice(&chunk);
            }
            Ok(None) => break,
            Err(_) => return plain(StatusCode::BAD_GATEWAY, "the picture broke off"),
        }
    }
    let mut out = Response::new(body);
    *out.status_mut() = status;
    let headers = out.headers_mut();
    headers.insert(header::CONTENT_TYPE, content_type);
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    if let Some(cache) = cache_control {
        headers.insert(header::CACHE_CONTROL, cache);
    }
    out
}

#[cfg(test)]
mod tests {
    use std::{sync::Arc, time::Duration};

    use wiremock::{
        Mock, MockServer, ResponseTemplate,
        matchers::{header as has_header, method, path, query_param},
    };

    use super::*;
    use crate::{
        connection::{http_client, origin},
        keychain::{MemoryStore, TokenStore},
    };

    fn uri(s: &str) -> http::Uri {
        s.parse().unwrap()
    }

    fn parse(s: &str) -> Result<ImageRequest, &'static str> {
        ImageRequest::parse(&uri(s))
    }

    const KEY: &str = "00112233445566778899aabbccddeeff";

    /// The address with the page's key, as the bundled page sends it.
    fn keyed(s: &str) -> String {
        let sep = if s.contains('?') { '&' } else { '?' };
        format!("{s}{sep}k={KEY}")
    }

    fn get(s: &str) -> http::Request<Vec<u8>> {
        http::Request::get(keyed(s)).body(Vec::new()).unwrap()
    }

    const PIC: &str = "https%3A%2F%2Fcdn.example%2Fa.png%3Fx%3D1%26y%3D2";

    #[test]
    fn reads_both_platform_forms() {
        let want = ImageRequest {
            url: url::Url::parse("https://cdn.example/a.png?x=1&y=2").unwrap(),
            width: Some(320),
        };
        for form in [
            format!("lumen-image://localhost/?url={PIC}&w=320"),
            format!("http://lumen-image.localhost/?url={PIC}&w=320"),
            format!("https://lumen-image.localhost/?url={PIC}&w=320"),
        ] {
            assert_eq!(parse(&form).unwrap(), want, "{form}");
        }
        assert_eq!(
            parse(&format!("lumen-image://localhost/?url={PIC}"))
                .unwrap()
                .width,
            None
        );
    }

    #[test]
    fn refuses_other_addresses() {
        for bad in [
            format!("lumen-image://evil.example/?url={PIC}"),
            format!("lumen-image://localhost:8080/?url={PIC}"),
            format!("http://lumen-image.localhost.evil.example/?url={PIC}"),
            format!("http://tauri.localhost/?url={PIC}"),
            format!("lumen/image://localhost/?url={PIC}"),
            format!("lumen-image://localhost/api/v1/library?url={PIC}"),
            format!("lumen-image://localhost/..%2Fapi?url={PIC}"),
        ] {
            if let Ok(u) = bad.parse::<http::Uri>() {
                assert!(ImageRequest::parse(&u).is_err(), "{bad}");
            }
        }
    }

    #[test]
    fn checks_the_picture_address() {
        for bad in [
            "lumen-image://localhost/",
            "lumen-image://localhost/?w=320",
            "lumen-image://localhost/?url=",
            "lumen-image://localhost/?url=file%3A%2F%2F%2Fetc%2Fpasswd",
            "lumen-image://localhost/?url=javascript%3Aalert(1)",
            "lumen-image://localhost/?url=data%3Aimage%2Fpng%3Bbase64%2CAAAA",
            "lumen-image://localhost/?url=ftp%3A%2F%2Fx.example%2Fa.png",
            "lumen-image://localhost/?url=%2Fapi%2Fv1%2Flibrary",
            "lumen-image://localhost/?url=not%20a%20url",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        // Two addresses: which one would the server read?
        assert!(parse(&format!("lumen-image://localhost/?url={PIC}&url={PIC}")).is_err());
    }

    #[test]
    fn refuses_overlong_addresses() {
        let at = |n: usize| {
            let base = "https://cdn.example/";
            let u = format!("{base}{}", "a".repeat(n - base.len()));
            format!(
                "lumen-image://localhost/?url={}",
                url::form_urlencoded::byte_serialize(u.as_bytes()).collect::<String>()
            )
        };
        assert!(parse(&at(MAX_URL)).is_ok());
        assert!(parse(&at(MAX_URL + 1)).is_err());
    }

    #[test]
    fn widths_are_digits_only() {
        let w = |w: &str| parse(&format!("lumen-image://localhost/?url={PIC}&w={w}"));
        assert_eq!(w("480").unwrap().width, Some(480));
        assert_eq!(w("0480").unwrap().width, Some(480));
        for bad in [
            "",
            "-1",
            "+1",
            "1.5",
            "1e3",
            "320px",
            "320%26x%3Dy",
            "123456",
            "0x10",
            "%20320",
        ] {
            assert!(w(bad).is_err(), "w={bad}");
        }
        assert!(w("480&w=960").is_err(), "two widths");
    }

    #[test]
    fn rebuilds_the_query_from_url_and_width_only() {
        let req = parse(&format!(
            "lumen-image://localhost/?download=true&url={PIC}&w=320&path=%2Fapi%2Fv1%2Fadmin&authorization=x&k={KEY}"
        ))
        .unwrap();
        assert_eq!(
            req.proxy_path(),
            "/api/v1/proxy/image?url=https%3A%2F%2Fcdn.example%2Fa.png%3Fx%3D1%26y%3D2&w=320"
        );
        let req = parse(&format!("lumen-image://localhost/?url={PIC}")).unwrap();
        assert_eq!(
            req.proxy_path(),
            "/api/v1/proxy/image?url=https%3A%2F%2Fcdn.example%2Fa.png%3Fx%3D1%26y%3D2"
        );
    }

    #[test]
    fn only_raster_types_pass() {
        assert!(is_raster("image/jpeg"));
        assert!(is_raster("IMAGE/PNG; charset=binary"));
        assert!(!is_raster("image/svg+xml"));
        assert!(!is_raster("Image/SVG+XML; charset=utf-8"));
        assert!(!is_raster("image/"));
        assert!(!is_raster("text/html"));
        assert!(!is_raster("application/json"));
        assert!(!is_raster(""));
    }

    async fn signed_in(server: &MockServer) -> Connection {
        signed_in_at(&server.uri())
    }

    fn signed_in_at(address: &str) -> Connection {
        let base = url::Url::parse(&format!("{address}/")).unwrap();
        let store = Arc::new(MemoryStore::default());
        store.set(&origin(&base), "lmn_kept").unwrap();
        Connection::new(base, http_client(), store)
    }

    fn slots() -> Semaphore {
        Semaphore::new(MAX_IN_FLIGHT)
    }

    #[tokio::test]
    async fn loads_through_the_proxy_with_the_token() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/proxy/image"))
            .and(query_param("url", "https://cdn.example/a.png?x=1&y=2"))
            .and(query_param("w", "320"))
            .and(has_header("authorization", "Bearer lmn_kept"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "image/jpeg")
                    .insert_header("cache-control", "private, max-age=31536000, immutable")
                    .insert_header("set-cookie", "x=y")
                    .set_body_bytes(vec![0xff, 0xd8, 0xff, 0xe0]),
            )
            .expect(1)
            .mount(&server)
            .await;
        let conn = signed_in(&server).await;
        let resp = serve(
            &get(&format!(
                "lumen-image://localhost/?url={PIC}&w=320&download=true"
            )),
            KEY,
            Some(&conn),
            &slots(),
        )
        .await;
        assert_eq!(resp.status(), 200);
        assert_eq!(resp.headers()["content-type"], "image/jpeg");
        assert_eq!(
            resp.headers()["cache-control"],
            "private, max-age=31536000, immutable"
        );
        assert_eq!(resp.headers()["x-content-type-options"], "nosniff");
        assert!(resp.headers().get("set-cookie").is_none());
        assert_eq!(resp.body(), &[0xff, 0xd8, 0xff, 0xe0]);
    }

    /// The CSP lets pictures load over `https:` only; plain-`http:` ones
    /// come through the scheme, and the server fetches them (lu-463).
    #[tokio::test]
    async fn plain_http_pictures_load_through_the_proxy() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/proxy/image"))
            .and(query_param("url", "http://old.example/a.jpg?s=1"))
            .and(has_header("authorization", "Bearer lmn_kept"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "image/jpeg")
                    .set_body_bytes(vec![0xff, 0xd8]),
            )
            .expect(2)
            .mount(&server)
            .await;
        let conn = signed_in(&server).await;
        for form in [
            "lumen-image://localhost/?url=http%3A%2F%2Fold.example%2Fa.jpg%3Fs%3D1",
            "http://lumen-image.localhost/?url=http%3A%2F%2Fold.example%2Fa.jpg%3Fs%3D1&w=160",
        ] {
            let resp = serve(&get(form), KEY, Some(&conn), &slots()).await;
            assert_eq!(resp.status(), 200, "{form}");
            assert_eq!(resp.body(), &[0xff, 0xd8], "{form}");
        }
    }

    #[test]
    fn download_paths_carry_the_checked_address_only() {
        let url = picture_url("https://cdn.example/a.png?x=1&y=2#frag").unwrap();
        assert_eq!(
            download_path(&url),
            "/api/v1/proxy/image?url=https%3A%2F%2Fcdn.example%2Fa.png%3Fx%3D1%26y%3D2%23frag&download=true"
        );
        for bad in [
            "",
            "/api/v1/library",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "data:image/png;base64,AAAA",
            "ftp://x.example/a.png",
            "https://",
            "not a url",
        ] {
            assert!(picture_url(bad).is_err(), "{bad}");
        }
        let long = format!("https://cdn.example/{}", "a".repeat(MAX_URL));
        assert!(picture_url(&long).is_err());
    }

    #[tokio::test]
    async fn originals_to_save_come_through_the_proxy_with_the_token() {
        let server = MockServer::start().await;
        let jpeg = vec![0xff, 0xd8, 0xff, 0xe0, 1, 2, 3];
        Mock::given(method("GET"))
            .and(path("/api/v1/proxy/image"))
            .and(query_param("url", "https://cdn.example/a.jpg"))
            .and(query_param("download", "true"))
            .and(has_header("authorization", "Bearer lmn_kept"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "image/jpeg")
                    .set_body_bytes(jpeg.clone()),
            )
            .expect(1)
            .mount(&server)
            .await;
        let conn = signed_in(&server).await;
        let url = picture_url("https://cdn.example/a.jpg").unwrap();
        assert_eq!(fetch_original(&conn, &url).await.unwrap(), jpeg);
    }

    #[tokio::test]
    async fn originals_to_save_are_raster_pictures_within_the_cap() {
        let server = MockServer::start().await;
        let answer = |pic: &str, r: ResponseTemplate| {
            Mock::given(query_param("url", format!("https://cdn.example/{pic}"))).respond_with(r)
        };
        answer(
            "svg",
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/svg+xml")
                .set_body_string("<svg/>"),
        )
        .mount(&server)
        .await;
        answer(
            "html",
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/html")
                .set_body_string("<script>"),
        )
        .mount(&server)
        .await;
        answer("refused", ResponseTemplate::new(415))
            .mount(&server)
            .await;
        answer("toolarge", ResponseTemplate::new(422))
            .mount(&server)
            .await;
        answer(
            "huge",
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/jpeg")
                .set_body_bytes(vec![0xff; files::MAX_IMAGE + 1]),
        )
        .mount(&server)
        .await;
        let conn = signed_in(&server).await;
        for pic in ["svg", "html", "refused", "toolarge", "huge"] {
            let url = picture_url(&format!("https://cdn.example/{pic}")).unwrap();
            assert!(fetch_original(&conn, &url).await.is_err(), "{pic}");
        }
    }

    #[tokio::test]
    async fn saving_needs_a_signed_in_connection() {
        let server = MockServer::start().await;
        Mock::given(wiremock::matchers::any())
            .respond_with(ResponseTemplate::new(200))
            .expect(0)
            .mount(&server)
            .await;
        let conn = signed_in(&server).await;
        conn.forget_token().await;
        let url = picture_url("https://cdn.example/a.jpg").unwrap();
        assert!(fetch_original(&conn, &url).await.is_err());
    }

    #[tokio::test]
    async fn refuses_what_isnt_a_raster_image() {
        let server = MockServer::start().await;
        Mock::given(query_param("url", "https://cdn.example/svg"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "image/svg+xml")
                    .set_body_string("<svg/>"),
            )
            .mount(&server)
            .await;
        Mock::given(query_param("url", "https://cdn.example/html"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/html")
                    .set_body_string("<script>"),
            )
            .mount(&server)
            .await;
        Mock::given(query_param("url", "https://cdn.example/refused"))
            .respond_with(
                ResponseTemplate::new(415)
                    .insert_header("content-type", "application/json")
                    .set_body_string(r#"{"error":"not_an_image"}"#),
            )
            .mount(&server)
            .await;
        let conn = signed_in(&server).await;
        for (pic, status) in [("svg", 415), ("html", 415), ("refused", 415)] {
            let resp = serve(
                &get(&format!(
                    "lumen-image://localhost/?url=https%3A%2F%2Fcdn.example%2F{pic}"
                )),
                KEY,
                Some(&conn),
                &slots(),
            )
            .await;
            assert_eq!(resp.status(), status, "{pic}");
            assert!(resp.body().is_empty(), "{pic}");
            assert!(resp.headers().get("content-type").is_none(), "{pic}");
        }
    }

    #[tokio::test]
    async fn a_401_is_passed_on_without_signing_out() {
        let server = MockServer::start().await;
        Mock::given(path("/api/v1/proxy/image"))
            .respond_with(ResponseTemplate::new(401).set_body_string(r#"{"error":"unauthorized"}"#))
            .mount(&server)
            .await;
        let conn = signed_in(&server).await;
        let resp = serve(
            &get(&format!("lumen-image://localhost/?url={PIC}")),
            KEY,
            Some(&conn),
            &slots(),
        )
        .await;
        assert_eq!(resp.status(), 401);
        assert!(resp.body().is_empty());
        assert!(
            conn.signed_in().await,
            "api_request decides about signing out"
        );
    }

    #[tokio::test]
    async fn signed_out_or_unconnected_sends_nothing() {
        let server = MockServer::start().await;
        Mock::given(wiremock::matchers::any())
            .respond_with(ResponseTemplate::new(200))
            .expect(0)
            .mount(&server)
            .await;
        let req = get(&format!("lumen-image://localhost/?url={PIC}"));
        assert_eq!(serve(&req, KEY, None, &slots()).await.status(), 401);
        let conn = signed_in(&server).await;
        conn.forget_token().await;
        assert_eq!(serve(&req, KEY, Some(&conn), &slots()).await.status(), 401);
        // Bad requests never reach the server either.
        let conn = signed_in(&server).await;
        for bad in [
            "lumen-image://localhost/?url=file%3A%2F%2F%2Fetc%2Fpasswd",
            "lumen-image://localhost/api/v1/library",
        ] {
            assert_eq!(
                serve(&get(bad), KEY, Some(&conn), &slots()).await.status(),
                400
            );
        }
        let post = http::Request::post(keyed(&format!("lumen-image://localhost/?url={PIC}")))
            .body(Vec::new())
            .unwrap();
        assert_eq!(serve(&post, KEY, Some(&conn), &slots()).await.status(), 405);
    }

    /// A frame inside the page (an embed) can point an `<img>` at the
    /// scheme too, but it doesn't have the page's key (lu-c21).
    #[tokio::test]
    async fn only_the_pages_key_opens_the_proxy() {
        let server = MockServer::start().await;
        Mock::given(wiremock::matchers::any())
            .respond_with(ResponseTemplate::new(200))
            .expect(0)
            .mount(&server)
            .await;
        let conn = signed_in(&server).await;
        let other = "ffeeddccbbaa99887766554433221100";
        for uri in [
            format!("lumen-image://localhost/?url={PIC}"),
            format!("lumen-image://localhost/?url={PIC}&k="),
            format!("lumen-image://localhost/?url={PIC}&k={other}"),
            format!("lumen-image://localhost/?url={PIC}&k={}", &KEY[..31]),
            format!("lumen-image://localhost/?url={PIC}&k={KEY}0"),
            format!("lumen-image://localhost/?url={PIC}&k={KEY}&k={other}"),
            format!("lumen-image://localhost/?url={PIC}&k={other}&k={KEY}"),
            format!("http://lumen-image.localhost/?url={PIC}&K={KEY}"),
        ] {
            let req = http::Request::get(&uri).body(Vec::new()).unwrap();
            let resp = serve(&req, KEY, Some(&conn), &slots()).await;
            assert_eq!(resp.status(), 403, "{uri}");
        }
    }

    #[test]
    fn keys_are_fresh_and_long() {
        let (a, b) = (new_key(), new_key());
        assert_ne!(a, b);
        assert_eq!(a.len(), 32);
        assert!(a.bytes().all(|c| c.is_ascii_hexdigit()));
    }

    #[tokio::test]
    async fn an_unreachable_server_is_a_502() {
        // A port nothing listens on.
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let conn = signed_in_at(&format!("http://127.0.0.1:{port}"));
        let resp = serve(
            &get(&format!("lumen-image://localhost/?url={PIC}")),
            KEY,
            Some(&conn),
            &slots(),
        )
        .await;
        assert_eq!(resp.status(), 502);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn requests_wait_for_a_free_slot() {
        let server = MockServer::start().await;
        Mock::given(path("/api/v1/proxy/image"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "image/png")
                    .set_delay(Duration::from_millis(150)),
            )
            .mount(&server)
            .await;
        let conn = Arc::new(signed_in(&server).await);
        let slots = Arc::new(Semaphore::new(2));
        let started = std::time::Instant::now();
        let tasks: Vec<_> = (0..4)
            .map(|_| {
                let (conn, slots) = (conn.clone(), slots.clone());
                tokio::spawn(async move {
                    let req = get(&format!("lumen-image://localhost/?url={PIC}&w=160"));
                    serve(&req, KEY, Some(&conn), &slots).await.status()
                })
            })
            .collect();
        for t in tasks {
            assert_eq!(t.await.unwrap(), 200);
        }
        // Four requests, two at a time: two rounds.
        assert!(started.elapsed() >= Duration::from_millis(300));
        assert_eq!(slots.available_permits(), 2);
    }
}
