//! HTML sanitising and text helpers. All feed HTML passes through here before
//! it is stored, so the UI can render it without further escaping.

use std::{borrow::Cow, collections::HashSet, sync::LazyLock};

use ammonia::{Builder, UrlRelative};
use scraper::{Html, Selector};
use url::Url;

static SELECT_IMG: LazyLock<Selector> = LazyLock::new(|| Selector::parse("img[src]").unwrap());
static SELECT_VIDEO: LazyLock<Selector> = LazyLock::new(|| Selector::parse("video").unwrap());
static SELECT_SOURCE: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse("source[src]").unwrap());

/// The ammonia policy: a generous set of content tags, inline styles reduced
/// to [`STYLE_PROPS`], iframes only from [`is_allowed_embed`] hosts, and
/// relative URLs resolved against `base` when there is one.
/// The `sandbox` every kept iframe gets: no top-level navigation.
pub const IFRAME_SANDBOX: &str = "allow-scripts allow-same-origin allow-popups allow-presentation";

fn builder(base: Option<&Url>) -> Builder<'static> {
    let mut b = Builder::default();
    b.add_tags([
        "figure",
        "figcaption",
        "picture",
        "source",
        "video",
        "audio",
        "track",
        "details",
        "summary",
        "mark",
        "time",
        "iframe",
    ])
    .add_generic_attributes(["dir", "lang", "title", "style"])
    .add_tag_attributes(
        "img",
        [
            "src", "srcset", "sizes", "alt", "width", "height", "loading",
        ],
    )
    .add_tag_attributes("source", ["src", "srcset", "type", "media", "sizes"])
    .add_tag_attributes(
        "video",
        [
            "src", "poster", "controls", "width", "height", "preload", "loop", "muted",
        ],
    )
    .add_tag_attributes("audio", ["src", "controls", "preload", "loop"])
    .add_tag_attributes("track", ["src", "kind", "srclang", "label"])
    .add_tag_attributes(
        "iframe",
        ["src", "width", "height", "allowfullscreen", "title"],
    )
    // Embeds run their own scripts but may not navigate the reader's tab.
    .set_tag_attribute_value("iframe", "sandbox", IFRAME_SANDBOX)
    .add_tag_attributes("time", ["datetime"])
    .add_tag_attributes("code", ["class"])
    .add_tag_attributes("pre", ["class"])
    .add_tag_attributes("span", ["class"])
    .link_rel(Some("noopener noreferrer nofollow"))
    .url_schemes(HashSet::from(["http", "https", "mailto", "magnet", "data"]))
    // Only embeds from well-known video hosts survive; everything else is dropped.
    .attribute_filter(|element, attribute, value| {
        if element == "iframe" && attribute == "src" {
            return if is_allowed_embed(value) {
                Some(value.into())
            } else {
                None
            };
        }
        // `data:` URLs only as image sources (inline pictures), never as
        // links, media or frames.
        if is_data_url(value) && !(element == "img" && attribute == "src") {
            return None;
        }
        if attribute == "style" {
            return filter_style(value).map(Cow::Owned);
        }
        if attribute == "class" {
            // Keep only syntax-highlighting hints like `language-rust`.
            let kept: Vec<&str> = value
                .split_whitespace()
                .filter(|c| c.starts_with("language-") || c.starts_with("lang-"))
                .collect();
            return if kept.is_empty() {
                None
            } else {
                Some(Cow::Owned(kept.join(" ")))
            };
        }
        Some(value.into())
    });
    if let Some(base) = base {
        b.url_relative(UrlRelative::RewriteWithBase(base.clone()));
    } else {
        b.url_relative(UrlRelative::PassThrough);
    }
    b
}

/// Does this URL attribute use the `data:` scheme (any case, leading spaces)?
fn is_data_url(value: &str) -> bool {
    value
        .trim_start()
        .get(..5)
        .is_some_and(|s| s.eq_ignore_ascii_case("data:"))
}

/// CSS properties feed HTML may set inline. Anything that can position,
/// load resources (`url()`), or run expressions is dropped.
const STYLE_PROPS: &[&str] = &[
    "color",
    "background-color",
    "font-weight",
    "font-style",
    "font-variant",
    "text-align",
    "text-decoration",
    "text-transform",
    "text-indent",
    "letter-spacing",
    "word-spacing",
    "line-height",
    "white-space",
    "vertical-align",
    "width",
    "max-width",
    "min-width",
    "height",
    "max-height",
    "min-height",
    "margin",
    "margin-top",
    "margin-right",
    "margin-bottom",
    "margin-left",
    "padding",
    "padding-top",
    "padding-right",
    "padding-bottom",
    "padding-left",
    "border",
    "border-top",
    "border-right",
    "border-bottom",
    "border-left",
    "border-color",
    "border-style",
    "border-width",
    "border-radius",
    "border-collapse",
    "border-spacing",
    "display",
    "float",
    "clear",
    "list-style-type",
    "aspect-ratio",
    "object-fit",
    "table-layout",
];

/// Keep only safe declarations from an inline `style` attribute.
pub fn filter_style(style: &str) -> Option<String> {
    let kept: Vec<String> = style
        .split(';')
        .filter_map(|decl| {
            let (prop, value) = decl.split_once(':')?;
            let prop = prop.trim().to_ascii_lowercase();
            let value = value.trim();
            let lower = value.to_ascii_lowercase();
            let unsafe_value = [
                "url(",
                "expression",
                "javascript:",
                "@import",
                "\\",
                "<",
                "var(",
            ]
            .iter()
            .any(|bad| lower.contains(bad));
            let display_ok = prop != "display"
                || matches!(
                    lower.as_str(),
                    "block"
                        | "inline"
                        | "inline-block"
                        | "none"
                        | "table"
                        | "table-row"
                        | "table-cell"
                        | "list-item"
                );
            (STYLE_PROPS.contains(&prop.as_str())
                && !value.is_empty()
                && !unsafe_value
                && display_ok)
                .then(|| format!("{prop}: {value}"))
        })
        .collect();
    (!kept.is_empty()).then(|| kept.join("; "))
}

/// Hosts whose `<iframe>` embeds are kept (https, default port). The web
/// and desktop CSPs allow exactly these in `frame-src`.
pub const EMBED_HOSTS: &[&str] = &[
    "www.youtube.com",
    "youtube.com",
    "www.youtube-nocookie.com",
    "player.vimeo.com",
    "player.bilibili.com",
    "w.soundcloud.com",
    "open.spotify.com",
    "embed.podcasts.apple.com",
    "www.dailymotion.com",
    "player.twitch.tv",
    "codepen.io",
    "gist.github.com",
];

/// Whether an `<iframe src>` is one of the [`EMBED_HOSTS`].
pub fn is_allowed_embed(src: &str) -> bool {
    Url::parse(src)
        .ok()
        .filter(|u| u.scheme() == "https" && u.port().is_none())
        .and_then(|u| u.host_str().map(|h| EMBED_HOSTS.contains(&h)))
        .unwrap_or(false)
}

/// Sanitise feed HTML, resolving relative URLs against `base`.
pub fn sanitize_html(html: &str, base: Option<&Url>) -> String {
    builder(base).clean(html).to_string()
}

/// Strip all markup and collapse whitespace.
pub fn html_to_text(html: &str) -> String {
    let frag = Html::parse_fragment(html);
    collapse_ws(&frag.root_element().text().collect::<Vec<_>>().join(" "))
}

/// Collapse runs of whitespace into single spaces and trim the ends.
pub fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Truncate to at most `max` characters on a word boundary, adding an ellipsis.
pub fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let cut: String = s.chars().take(max).collect();
    let cut = match cut.rfind(char::is_whitespace) {
        Some(i) if i > max / 2 => &cut[..i],
        _ => &cut,
    };
    format!("{}…", cut.trim_end())
}

/// Image URLs in (already sanitised, absolute) HTML, skipping tracking pixels.
pub fn extract_images(html: &str, limit: usize) -> Vec<String> {
    let doc = Html::parse_fragment(html);
    let mut out = vec![];
    for img in doc.select(&SELECT_IMG) {
        let el = img.value();
        let tiny = |a: &str| {
            el.attr(a)
                .and_then(|v| v.parse::<u32>().ok())
                .is_some_and(|v| v <= 2)
        };
        if tiny("width") || tiny("height") {
            continue;
        }
        if let Some(src) = el.attr("src")
            && src.starts_with("http")
            && !out.iter().any(|s| s == src)
        {
            out.push(src.to_string());
            if out.len() >= limit {
                break;
            }
        }
    }
    out
}

/// A `<video>` found in content: its file and its poster, either of which
/// may be missing (never both).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineVideo {
    /// `src`, else the first `<source src>`.
    pub src: Option<String>,
    /// The `<source>`'s `type`, when the file came from one.
    pub mime: Option<String>,
    /// The picture shown before it plays.
    pub poster: Option<String>,
}

/// Videos in (already sanitised, absolute) HTML that have a web address to
/// play or a poster to show. Feeds such as RSSHub's Instagram reels carry
/// their only picture as a poster, so this is how those get one.
pub fn extract_videos(html: &str, limit: usize) -> Vec<InlineVideo> {
    let doc = Html::parse_fragment(html);
    let web = |v: Option<&str>| v.filter(|v| v.starts_with("http")).map(String::from);
    let mut out: Vec<InlineVideo> = vec![];
    for video in doc.select(&SELECT_VIDEO) {
        if out.len() >= limit {
            break;
        }
        let el = video.value();
        let source = video
            .select(&SELECT_SOURCE)
            .find(|s| web(s.attr("src")).is_some());
        let (src, mime) = match web(el.attr("src")) {
            Some(src) => (Some(src), None),
            None => (
                source.and_then(|s| web(s.attr("src"))),
                source.and_then(|s| s.attr("type")).map(String::from),
            ),
        };
        let found = InlineVideo {
            src,
            mime,
            poster: web(el.attr("poster")),
        };
        if (found.src.is_some() || found.poster.is_some()) && !out.contains(&found) {
            out.push(found);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_scripts_and_handlers_and_resolves_urls() {
        let base = Url::parse("https://blog.example/posts/1").unwrap();
        let out = sanitize_html(
            r#"<p onclick="x()">Hi <script>alert(1)</script><a href="/about">a</a><img src="pic.png"></p>"#,
            Some(&base),
        );
        assert!(!out.contains("script") && !out.contains("onclick"));
        assert!(out.contains(r#"href="https://blog.example/about""#));
        assert!(out.contains(r#"src="https://blog.example/posts/pic.png""#));
        assert!(out.contains("noopener"));
    }

    #[test]
    fn data_urls_only_as_image_sources() {
        let out = sanitize_html(
            r#"<img src="data:image/png;base64,AAAA"><a href="data:text/html,x">a</a><a href=" DATA:text/html,x">b</a><video src="Data:video/mp4,x"></video><img srcset="data:image/png;base64,AAAA 2x" src="https://x/a.png">"#,
            None,
        );
        assert!(
            out.contains(r#"<img src="data:image/png;base64,AAAA">"#),
            "{out}"
        );
        assert_eq!(
            out.to_ascii_lowercase().matches("data:").count(),
            1,
            "{out}"
        );
    }

    #[test]
    fn inline_styles_are_filtered() {
        assert_eq!(
            filter_style("color: red; position: fixed; top:0").as_deref(),
            Some("color: red")
        );
        assert_eq!(filter_style("background-color: url(x)"), None);
        assert_eq!(
            filter_style("background: url(https://t.example/p.gif)"),
            None
        );
        assert_eq!(filter_style("width: expression(alert(1))"), None);
        assert_eq!(filter_style("display: flex"), None);
        let out = sanitize_html(r#"<p style="text-align:center;z-index:9999">x</p>"#, None);
        assert!(out.contains(r#"style="text-align: center""#), "{out}");
    }

    #[test]
    fn iframes_only_from_allowed_hosts() {
        let ok = sanitize_html(
            r#"<iframe src="https://www.youtube.com/embed/x"></iframe>"#,
            None,
        );
        assert!(ok.contains("youtube.com/embed/x"));
        assert!(
            ok.contains(&format!(r#"sandbox="{IFRAME_SANDBOX}""#)),
            "{ok}"
        );
        let forged = sanitize_html(
            r#"<iframe src="https://www.youtube.com/embed/x" sandbox="allow-top-navigation"></iframe>"#,
            None,
        );
        assert!(!forged.contains("allow-top-navigation"), "{forged}");
        let bad = sanitize_html(r#"<iframe src="https://evil.example/x"></iframe>"#, None);
        assert!(!bad.contains("evil"));
    }

    #[test]
    fn keeps_code_language_classes_only() {
        let out = sanitize_html(
            r#"<pre class="x language-rust y"><code class="hljs">1</code></pre>"#,
            None,
        );
        assert!(out.contains(r#"class="language-rust""#));
        assert!(!out.contains("hljs"));
    }

    #[test]
    fn text_helpers() {
        assert_eq!(html_to_text("<p>a  <b>b</b>\n c</p>"), "a b c");
        assert_eq!(truncate("hello wonderful world", 17), "hello wonderful…");
        assert_eq!(truncate("short", 17), "short");
        let imgs = extract_images(
            r#"<img src="https://t.co/p.gif" width="1" height="1"><img src="https://x/a.jpg"><img src="https://x/a.jpg">"#,
            5,
        );
        assert_eq!(imgs, vec!["https://x/a.jpg"]);
    }

    #[test]
    fn videos_with_a_file_or_a_poster() {
        let html = sanitize_html(
            r#"<video controls poster="https://x/p.jpg" src="https://x/v.mp4"></video>
               <video poster="https://x/only.jpg"></video>
               <video><source src="v.webm" type="video/webm"><source src="https://x/v2.webm" type="video/webm"></video>
               <video src="data:video/mp4,x"></video>
               <video controls poster="https://x/p.jpg" src="https://x/v.mp4"></video>"#,
            None,
        );
        let videos = extract_videos(&html, 5);
        assert_eq!(
            videos,
            vec![
                InlineVideo {
                    src: Some("https://x/v.mp4".into()),
                    mime: None,
                    poster: Some("https://x/p.jpg".into()),
                },
                InlineVideo {
                    src: None,
                    mime: None,
                    poster: Some("https://x/only.jpg".into()),
                },
                InlineVideo {
                    src: Some("https://x/v2.webm".into()),
                    mime: Some("video/webm".into()),
                    poster: None,
                },
            ]
        );
        assert_eq!(extract_videos(&html, 1).len(), 1);
    }
}
