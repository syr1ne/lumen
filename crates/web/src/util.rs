//! Small browser helpers: local preferences, time formatting, image proxy URLs.

use lumen_types::encode_component;

fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

/// Per-device UI preference (theme, pane widths). Never required for correctness.
pub fn load_pref(key: &str) -> Option<String> {
    storage()?.get_item(&format!("lumen.{key}")).ok().flatten()
}

pub fn save_pref(key: &str, value: &str) {
    if let Some(s) = storage() {
        let _ = s.set_item(&format!("lumen.{key}"), value);
    }
}

/// The main pointer can hover (a mouse or trackpad, not a touch screen).
pub fn has_hover() -> bool {
    web_sys::window()
        .and_then(|w| w.match_media("(hover: hover)").ok().flatten())
        .is_some_and(|m| m.matches())
}

pub fn now_ms() -> f64 {
    js_sys::Date::now()
}

/// "now", "5m", "3h", "2d", or a short date for older items.
pub fn relative_time(ts_ms: i64) -> String {
    let diff = ((now_ms() - ts_ms as f64) / 1000.0).max(0.0) as i64;
    match diff {
        0..=59 => crate::i18n::t("now"),
        60..=3599 => crate::tf!("{n}m", n = diff / 60),
        3600..=86_399 => crate::tf!("{n}h", n = diff / 3600),
        86_400..=604_799 => crate::tf!("{n}d", n = diff / 86_400),
        _ if !crate::appearance::date_format().is_empty() => numeric_date(ts_ms, false),
        _ => {
            // Month names and order follow the UI language.
            let d = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(ts_ms as f64));
            let this_year = js_sys::Date::new_0().get_full_year();
            let opts = js_sys::Object::new();
            let set = |k: &str, v: &str| {
                let _ = js_sys::Reflect::set(&opts, &k.into(), &v.into());
            };
            set("month", "short");
            set("day", "numeric");
            if d.get_full_year() != this_year {
                set("year", "numeric");
            }
            d.to_locale_date_string(&crate::i18n::lang(), &opts).into()
        }
    }
}

/// A date as YYYY-MM-DD, DD/MM/YYYY or MM/DD/YYYY (the date format
/// preference), optionally with the time.
fn numeric_date(ts_ms: i64, with_time: bool) -> String {
    let d = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(ts_ms as f64));
    let (y, m, day) = (d.get_full_year(), d.get_month() + 1, d.get_date());
    let date = match crate::appearance::date_format().as_str() {
        "dmy" => format!("{day:02}/{m:02}/{y}"),
        "mdy" => format!("{m:02}/{day:02}/{y}"),
        _ => format!("{y}-{m:02}-{day:02}"),
    };
    if with_time {
        format!("{date} {:02}:{:02}", d.get_hours(), d.get_minutes())
    } else {
        date
    }
}

/// Full local date and time, for tooltips and the reader header.
pub fn full_date(ts_ms: i64) -> String {
    if !crate::appearance::date_format().is_empty() {
        return numeric_date(ts_ms, true);
    }
    let d = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(ts_ms as f64));
    d.to_locale_string("default", &js_sys::Object::new())
        .as_string()
        .unwrap_or_default()
}

/// Route an image through Lumen's proxy (hides the reader from image hosts).
pub fn proxied(url: &str, enabled: bool) -> String {
    if enabled && (url.starts_with("http://") || url.starts_with("https://")) {
        format!("/api/proxy/image?url={}", encode_component(url))
    } else {
        url.to_string()
    }
}

/// Search snippets come from indexed HTML: keep only the `<mark>` highlights
/// and escape everything else.
pub fn safe_snippet(s: &str) -> String {
    let marked = s.replace("<mark>", "\u{1}").replace("</mark>", "\u{2}");
    let mut text = String::with_capacity(marked.len());
    let mut in_tag = false;
    for c in marked.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => text.push(c),
            _ => {}
        }
    }
    let escaped = text
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;");
    escaped
        .replace('\u{1}', "<mark>")
        .replace('\u{2}', "</mark>")
}

/// Hostname of a URL, for compact display.
pub fn host(url: &str) -> String {
    url.split("://")
        .nth(1)
        .unwrap_or(url)
        .split('/')
        .next()
        .unwrap_or("")
        .trim_start_matches("www.")
        .to_string()
}

/// Window inner size in CSS pixels.
pub fn viewport() -> (f64, f64) {
    web_sys::window()
        .map(|w| {
            let f = |v: Result<wasm_bindgen::JsValue, _>| {
                v.ok().and_then(|v| v.as_f64()).unwrap_or(1024.0)
            };
            (f(w.inner_width()), f(w.inner_height()))
        })
        .unwrap_or((1024.0, 768.0))
}

pub fn copy_to_clipboard(text: &str) {
    if let Some(w) = web_sys::window() {
        let _ = w.navigator().clipboard().write_text(text);
    }
}

pub fn open_in_new_tab(url: &str) {
    // In the app shell, the system browser (iOS has no second window).
    if crate::desktop::is_desktop() {
        crate::desktop::fire("open_external", serde_json::json!({ "url": url }));
        return;
    }
    if let Some(w) = web_sys::window() {
        let _ = w.open_with_url_and_target_and_features(url, "_blank", "noopener,noreferrer");
    }
}

/// Plain text of an HTML fragment. Parsed in an inert `<template>`, so
/// nothing in it loads or runs.
pub fn html_text(html: &str) -> String {
    use wasm_bindgen::JsCast;
    let Some(t) = leptos::prelude::document()
        .create_element("template")
        .ok()
        .and_then(|e| e.dyn_into::<web_sys::HtmlTemplateElement>().ok())
    else {
        return String::new();
    };
    t.set_inner_html(html);
    t.content()
        .text_content()
        .unwrap_or_default()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Clear this browser's Lumen data (local storage, service worker caches)
/// and reload.
pub fn reset_device() {
    use leptos::prelude::window;
    if let Ok(Some(s)) = window().local_storage() {
        let _ = s.clear();
    }
    if let Ok(Some(s)) = window().session_storage() {
        let _ = s.clear();
    }
    leptos::task::spawn_local(async move {
        if let Ok(caches) = window().caches()
            && let Ok(keys) = wasm_bindgen_futures::JsFuture::from(caches.keys()).await
        {
            let keys: js_sys::Array = keys.into();
            for k in keys.iter() {
                if let Some(k) = k.as_string() {
                    let _ = wasm_bindgen_futures::JsFuture::from(caches.delete(&k)).await;
                }
            }
        }
        let _ = window().location().reload();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snippets_keep_only_marks() {
        assert_eq!(
            safe_snippet("a <p>b</p> <mark>rust</mark> <img src=x onerror=alert(1)> & c"),
            "a b <mark>rust</mark>  &amp; c"
        );
        // Text inside a broken tag is dropped rather than risk emitting markup.
        assert_eq!(safe_snippet("<scr<mark>ipt</mark>>"), "");
    }

    #[test]
    fn hosts() {
        assert_eq!(host("https://www.example.com/a/b"), "example.com");
        assert_eq!(host("http://blog.test"), "blog.test");
    }
}
