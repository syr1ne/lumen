//! `GET /embed/youtube/{id}`: a page whose only content is YouTube's
//! privacy-enhanced player, for the desktop app.
//!
//! YouTube's player refuses to start ("Error 153") without a `Referer`,
//! and the desktop app's page (`tauri://localhost`) sends none. The app
//! frames this page instead, so the player is framed by the server's origin
//! and gets that as its referrer. The app's iframe carries no cookie or
//! token, so the route is public: it reads nothing but a checked video id
//! and two numbers, and serves a static page without scripts.

use std::sync::LazyLock;

use axum::{
    Router,
    extract::{Path, RawQuery},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use base64::Engine as _;
use sha2::{Digest, Sha256};

/// The only player the page frames.
pub const PLAYER: &str = "https://www.youtube-nocookie.com/embed/";

/// The highest `start` passed on (seconds; about eleven days). Larger or
/// malformed values are dropped, not refused.
pub const MAX_START: u32 = 999_999;

/// Pages that may frame this one: the desktop app (`tauri://localhost` on
/// macOS and Linux, `http(s)://tauri.localhost` on Windows) and the server's
/// own web client.
pub const FRAME_ANCESTORS: &str =
    "'self' tauri://localhost http://tauri.localhost https://tauri.localhost";

const STYLE: &str = "html,body{margin:0;width:100%;height:100%;overflow:hidden;background:#000}\
     iframe{display:block;width:100%;height:100%;border:0}";

/// The page's CSP: no scripts, no requests of its own, the one player frame
/// and the one inline style (by hash).
pub static CSP: LazyLock<String> = LazyLock::new(|| {
    let hash = base64::engine::general_purpose::STANDARD.encode(Sha256::digest(STYLE));
    format!(
        "default-src 'none'; frame-src https://www.youtube-nocookie.com; \
         style-src 'sha256-{hash}'; base-uri 'none'; form-action 'none'; \
         frame-ancestors {FRAME_ANCESTORS}"
    )
});

/// The routes, stateless. `serve.rs` mounts them outside the API's and the
/// web client's header layers, which forbid framing and referrers.
pub fn router() -> Router {
    Router::new().route("/embed/youtube/{id}", get(youtube))
}

/// A YouTube video id: exactly 11 of `A-Z a-z 0-9 _ -`.
pub fn is_video_id(id: &str) -> bool {
    id.len() == 11
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// What the page passes to the player: `autoplay=1` and `start=<seconds>`
/// when given and valid; everything else in the query is ignored.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct PlayerOptions {
    pub autoplay: bool,
    pub start: Option<u32>,
}

impl PlayerOptions {
    pub fn from_query(query: Option<&str>) -> Self {
        let mut options = Self::default();
        for (key, value) in url::form_urlencoded::parse(query.unwrap_or("").as_bytes()) {
            match &*key {
                "autoplay" => options.autoplay = value == "1",
                "start" => {
                    options.start = (!value.is_empty()
                        && value.len() <= 6
                        && value.bytes().all(|b| b.is_ascii_digit()))
                    .then(|| value.parse().ok())
                    .flatten()
                    .filter(|s| *s <= MAX_START);
                }
                _ => {}
            }
        }
        options
    }
}

/// The player's address. The id is checked and the options are numbers,
/// so nothing here needs escaping beyond the `&` between parameters.
pub fn player_url(id: &str, options: &PlayerOptions) -> String {
    let mut params = Vec::new();
    if options.autoplay {
        params.push("autoplay=1".to_owned());
    }
    if let Some(start) = options.start {
        params.push(format!("start={start}"));
    }
    if params.is_empty() {
        format!("{PLAYER}{id}")
    } else {
        format!("{PLAYER}{id}?{}", params.join("&"))
    }
}

/// HTML-escapes text for an attribute value.
fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// The whole page.
pub fn page(id: &str, options: &PlayerOptions) -> String {
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
         <title>YouTube</title><style>{STYLE}</style></head><body>\
         <iframe src=\"{src}\" title=\"YouTube video player\" \
         allow=\"autoplay; encrypted-media; picture-in-picture; fullscreen\" allowfullscreen \
         referrerpolicy=\"strict-origin-when-cross-origin\"></iframe></body></html>",
        src = escape(&player_url(id, options)),
    )
}

async fn youtube(Path(id): Path<String>, RawQuery(query): RawQuery) -> Response {
    let nosniff = (
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    if !is_video_id(&id) {
        return (StatusCode::NOT_FOUND, [nosniff]).into_response();
    }
    let options = PlayerOptions::from_query(query.as_deref());
    let csp = HeaderValue::from_str(&CSP).expect("the CSP is a valid header value");
    (
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/html; charset=utf-8"),
            ),
            (header::CONTENT_SECURITY_POLICY, csp),
            // YouTube sees the server's origin, never a path.
            (
                header::REFERRER_POLICY,
                HeaderValue::from_static("strict-origin-when-cross-origin"),
            ),
            nosniff,
            // The same id and options always give the same page.
            (
                header::CACHE_CONTROL,
                HeaderValue::from_static("public, max-age=86400"),
            ),
        ],
        page(&id, &options),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_ids_are_checked() {
        assert!(is_video_id("aqz-KE-bpKQ"));
        assert!(is_video_id("dQw4w9WgXcQ"));
        assert!(is_video_id("___________"));
        for bad in [
            "",
            "short",
            "aqz-KE-bpKQx",
            "aqz-KE-bpK",
            "aqz KE-bpKQ",
            "aqz-KE-bp\"Q",
            "aqz-KE-bp<Q",
            "aqz-KE-bp/Q",
            "aqz-KE-bpKé",
        ] {
            assert!(!is_video_id(bad), "{bad}");
        }
    }

    #[test]
    fn only_autoplay_and_start_are_read() {
        let o = |q: &str| PlayerOptions::from_query(Some(q));
        assert_eq!(PlayerOptions::from_query(None), PlayerOptions::default());
        assert_eq!(
            o("autoplay=1&start=90"),
            PlayerOptions {
                autoplay: true,
                start: Some(90)
            }
        );
        assert!(!o("autoplay=true").autoplay);
        assert!(!o("autoplay=0").autoplay);
        assert_eq!(o("start=0").start, Some(0));
        assert_eq!(o(&format!("start={MAX_START}")).start, Some(MAX_START));
        for bad in ["-1", "1e3", "+5", " 5", "5s", "1000000", "0000001", "", "x"] {
            assert_eq!(o(&format!("start={bad}")).start, None, "{bad}");
        }
        assert_eq!(
            o("list=PL1&origin=https://evil.example&mute=1&controls=0"),
            PlayerOptions::default()
        );
    }

    #[test]
    fn player_addresses() {
        let id = "aqz-KE-bpKQ";
        assert_eq!(
            player_url(id, &PlayerOptions::default()),
            "https://www.youtube-nocookie.com/embed/aqz-KE-bpKQ"
        );
        assert_eq!(
            player_url(
                id,
                &PlayerOptions {
                    autoplay: true,
                    start: Some(30)
                }
            ),
            "https://www.youtube-nocookie.com/embed/aqz-KE-bpKQ?autoplay=1&start=30"
        );
        assert_eq!(
            player_url(
                id,
                &PlayerOptions {
                    autoplay: false,
                    start: Some(5)
                }
            ),
            "https://www.youtube-nocookie.com/embed/aqz-KE-bpKQ?start=5"
        );
    }

    #[test]
    fn the_page_is_one_escaped_frame_without_scripts() {
        let html = page(
            "aqz-KE-bpKQ",
            &PlayerOptions {
                autoplay: true,
                start: Some(7),
            },
        );
        assert!(html.contains(
            r#"src="https://www.youtube-nocookie.com/embed/aqz-KE-bpKQ?autoplay=1&amp;start=7""#
        ));
        assert!(html.contains("allowfullscreen"));
        assert!(
            html.contains(r#"allow="autoplay; encrypted-media; picture-in-picture; fullscreen""#)
        );
        assert!(html.contains(r#"referrerpolicy="strict-origin-when-cross-origin""#));
        assert_eq!(html.matches("<iframe").count(), 1);
        assert!(!html.contains("<script"));
        assert_eq!(
            escape(r#"<a href="x">'&'</a>"#),
            "&lt;a href=&quot;x&quot;&gt;&#39;&amp;&#39;&lt;/a&gt;"
        );
    }

    #[test]
    fn the_csp_allows_only_the_player_and_its_style() {
        let csp = CSP.as_str();
        assert!(csp.starts_with("default-src 'none'; "));
        assert!(csp.contains("frame-src https://www.youtube-nocookie.com;"));
        assert!(!csp.contains("script-src"));
        assert!(!csp.contains("unsafe"));
        let hash = base64::engine::general_purpose::STANDARD.encode(Sha256::digest(STYLE));
        assert!(csp.contains(&format!("style-src 'sha256-{hash}'")));
        assert!(
            page("aqz-KE-bpKQ", &PlayerOptions::default())
                .contains(&format!("<style>{STYLE}</style>"))
        );
        assert!(csp.ends_with(
            "frame-ancestors 'self' tauri://localhost http://tauri.localhost https://tauri.localhost"
        ));
    }
}
