//! Reader extras: code colouring, table of contents, find in article,
//! external-link confirmation, printing and quote cards.

use leptos::{prelude::*, task::spawn_local};
use wasm_bindgen::{JsCast, JsValue};

use crate::{
    i18n::t,
    state::{App, Modal},
    tf,
};

// ── Code colouring ──────────────────────────────────────────────────────────

const KEYWORDS: &[&str] = &[
    "as",
    "async",
    "await",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "def",
    "default",
    "defer",
    "do",
    "elif",
    "else",
    "enum",
    "except",
    "export",
    "extends",
    "false",
    "final",
    "finally",
    "fn",
    "for",
    "from",
    "func",
    "function",
    "go",
    "if",
    "impl",
    "import",
    "in",
    "interface",
    "is",
    "lambda",
    "let",
    "loop",
    "match",
    "mod",
    "mut",
    "new",
    "nil",
    "None",
    "not",
    "null",
    "of",
    "or",
    "and",
    "package",
    "pass",
    "pub",
    "raise",
    "return",
    "self",
    "Self",
    "static",
    "struct",
    "super",
    "switch",
    "this",
    "throw",
    "trait",
    "true",
    "True",
    "False",
    "try",
    "type",
    "typeof",
    "undefined",
    "use",
    "val",
    "var",
    "void",
    "where",
    "while",
    "with",
    "yield",
];

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// HTML for `code` with comments, strings, numbers and keywords in spans.
/// Language-agnostic on purpose: good enough for articles, tiny to ship.
pub fn highlight(code: &str, hash_comments: bool) -> String {
    let chars: Vec<char> = code.chars().collect();
    let mut out = String::with_capacity(code.len() * 2);
    let mut i = 0;
    let span = |out: &mut String, class: &str, text: &str| {
        out.push_str(&format!("<span class=\"tok-{class}\">{}</span>", esc(text)));
    };
    while i < chars.len() {
        let c = chars[i];
        let rest = |n: usize| chars.get(i + n).copied();
        // Comments.
        if (c == '/' && rest(1) == Some('/')) || (hash_comments && c == '#') {
            let end = chars[i..]
                .iter()
                .position(|&x| x == '\n')
                .map_or(chars.len(), |p| i + p);
            span(&mut out, "c", &chars[i..end].iter().collect::<String>());
            i = end;
            continue;
        }
        if c == '/' && rest(1) == Some('*') {
            let mut end = i + 2;
            while end + 1 < chars.len() && !(chars[end] == '*' && chars[end + 1] == '/') {
                end += 1;
            }
            let end = (end + 2).min(chars.len());
            span(&mut out, "c", &chars[i..end].iter().collect::<String>());
            i = end;
            continue;
        }
        // Strings.
        if c == '"' || c == '\'' || c == '`' {
            let mut end = i + 1;
            while end < chars.len() && chars[end] != c && chars[end] != '\n' {
                if chars[end] == '\\' {
                    end += 1;
                }
                end += 1;
            }
            let end = (end + 1).min(chars.len());
            span(&mut out, "s", &chars[i..end].iter().collect::<String>());
            i = end;
            continue;
        }
        // Numbers.
        if c.is_ascii_digit() && (i == 0 || !chars[i - 1].is_alphanumeric() && chars[i - 1] != '_')
        {
            let end = chars[i..]
                .iter()
                .position(|x| !(x.is_ascii_alphanumeric() || *x == '.' || *x == '_'))
                .map_or(chars.len(), |p| i + p);
            span(&mut out, "n", &chars[i..end].iter().collect::<String>());
            i = end;
            continue;
        }
        // Words.
        if c.is_alphabetic() || c == '_' {
            let end = chars[i..]
                .iter()
                .position(|x| !(x.is_alphanumeric() || *x == '_'))
                .map_or(chars.len(), |p| i + p);
            let word: String = chars[i..end].iter().collect();
            if KEYWORDS.contains(&word.as_str()) {
                span(&mut out, "k", &word);
            } else if chars.get(end) == Some(&'(') {
                span(&mut out, "f", &word);
            } else {
                out.push_str(&esc(&word));
            }
            i = end;
            continue;
        }
        out.push_str(&esc(&c.to_string()));
        i += 1;
    }
    out
}

/// Colour every code block inside `root` (once).
pub fn highlight_code(root: &web_sys::Element) {
    let Ok(blocks) = root.query_selector_all("pre") else {
        return;
    };
    for i in 0..blocks.length() {
        let Some(pre) = blocks
            .get(i)
            .and_then(|n| n.dyn_into::<web_sys::Element>().ok())
        else {
            continue;
        };
        if pre.has_attribute("data-hl") {
            continue;
        }
        let target = pre
            .query_selector("code")
            .ok()
            .flatten()
            .unwrap_or_else(|| pre.clone());
        // Leave blocks with markup (links, our own highlights) alone.
        if target.children().length() > 0 {
            continue;
        }
        let text = target.text_content().unwrap_or_default();
        if text.len() > 200_000 {
            continue;
        }
        let class = format!(
            "{} {}",
            pre.get_attribute("class").unwrap_or_default(),
            target.get_attribute("class").unwrap_or_default()
        )
        .to_lowercase();
        let hash = [
            "python",
            "py",
            "shell",
            "bash",
            "sh",
            "zsh",
            "ruby",
            "rb",
            "yaml",
            "yml",
            "toml",
            "perl",
            "r",
            "elixir",
            "makefile",
            "dockerfile",
            "nix",
        ]
        .iter()
        .any(|l| class.contains(&format!("language-{l}")) || class.contains(&format!("lang-{l}")))
            || text.starts_with("#!")
            || text.lines().next().is_some_and(|l| l.starts_with("$ "));
        target.set_inner_html(&highlight(&text, hash));
        let _ = pre.set_attribute("data-hl", "");
    }
}

// ── Table of contents ───────────────────────────────────────────────────────

#[derive(Clone, PartialEq)]
pub struct Heading {
    pub id: String,
    pub text: String,
    pub level: u8,
}

/// The article's h2/h3 headings (each given an id to jump to).
pub fn headings(root: &web_sys::Element) -> Vec<Heading> {
    let mut out = vec![];
    let Ok(list) = root.query_selector_all("h2, h3") else {
        return out;
    };
    for i in 0..list.length() {
        let Some(h) = list
            .get(i)
            .and_then(|n| n.dyn_into::<web_sys::Element>().ok())
        else {
            continue;
        };
        let text = h.text_content().unwrap_or_default().trim().to_string();
        if text.is_empty() {
            continue;
        }
        let id = format!("lumen-h-{i}");
        h.set_id(&id);
        out.push(Heading {
            id,
            text: text.chars().take(120).collect(),
            level: if h.tag_name().eq_ignore_ascii_case("h2") {
                2
            } else {
                3
            },
        });
    }
    out
}

/// "Contents" for articles with three or more headings.
#[component]
pub fn Toc(headings: RwSignal<Vec<Heading>>) -> impl IntoView {
    view! {
        <Show when=move || headings.with(|h| h.len() >= 3)>
            <details class="toc">
                <summary>{t("Contents")}</summary>
                <ol>
                    {move || headings.get().into_iter().map(|h| {
                        let id = h.id.clone();
                        view! {
                            <li class:sub=h.level == 3>
                                <button class="link" on:click=move |_| {
                                    if let Some(el) = document().get_element_by_id(&id) { el.scroll_into_view(); }
                                }>{h.text}</button>
                            </li>
                        }
                    }).collect_view()}
                </ol>
            </details>
        </Show>
    }
}

// ── Find in article ─────────────────────────────────────────────────────────

/// `window.find` (WebKit and Chromium): select the next match.
fn find(text: &str, backwards: bool) -> bool {
    let w = window();
    let Ok(f) = js_sys::Reflect::get(&w, &JsValue::from_str("find")) else {
        return false;
    };
    let Ok(f) = f.dyn_into::<js_sys::Function>() else {
        return false;
    };
    let args = js_sys::Array::of5(
        &JsValue::from_str(text),
        &JsValue::FALSE,
        &JsValue::from_bool(backwards),
        &JsValue::TRUE,
        &JsValue::FALSE,
    );
    f.apply(&w, &args)
        .ok()
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

/// The find bar (⌘F in the desktop app, where the web view has none).
#[component]
pub fn FindBar(open: RwSignal<bool>) -> impl IntoView {
    let text = RwSignal::new(String::new());
    let missing = RwSignal::new(false);
    let input = NodeRef::<leptos::html::Input>::new();
    Effect::new(move |_| {
        if open.get()
            && let Some(i) = input.get()
        {
            let _ = i.focus();
            i.select();
        }
    });
    let go = move |back: bool| {
        let t = text.get_untracked();
        if !t.is_empty() {
            missing.set(!find(&t, back));
        }
    };
    view! {
        <Show when=move || open.get()>
            <div class="find-bar" role="search">
                <input node_ref=input type="search" placeholder=t("Find in page") aria-label=t("Find in page")
                    class:missing=move || missing.get()
                    prop:value=move || text.get()
                    on:input=move |ev| text.set(event_target_value(&ev))
                    on:keydown=move |ev| match ev.key().as_str() {
                        "Enter" => { ev.prevent_default(); go(ev.shift_key()); }
                        "Escape" => { ev.prevent_default(); open.set(false); }
                        _ => {}
                    } />
                <button class="icon-btn small" aria-label=t("Previous match") on:click=move |_| go(true)>"↑"</button>
                <button class="icon-btn small" aria-label=t("Next match") on:click=move |_| go(false)>"↓"</button>
                <button class="icon-btn small" aria-label=t("Close") on:click=move |_| open.set(false)>"×"</button>
            </div>
        </Show>
    }
}

// ── External links ──────────────────────────────────────────────────────────

thread_local! {
    static PENDING_URL: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// The link waiting for confirmation.
pub fn pending_url() -> String {
    PENDING_URL.with(|u| u.borrow().clone())
}

/// Ask before opening `url` (Modal::ExternalLink).
pub fn confirm_open(app: App, url: String) {
    PENDING_URL.with(|u| *u.borrow_mut() = url);
    app.modal.set(Modal::ExternalLink);
}

/// ⌘F opens the find bar in the desktop app (browsers have their own).
pub fn install(app: App) {
    if !crate::desktop::is_desktop() {
        return;
    }
    let _ = window_event_listener(leptos::ev::keydown, move |ev| {
        if (ev.meta_key() || ev.ctrl_key()) && ev.key().eq_ignore_ascii_case("f") {
            ev.prevent_default();
            app.find_open.set(true);
        }
    });
}

fn host_of(url: &str) -> Option<String> {
    web_sys::Url::new(url)
        .ok()
        .map(|u| u.hostname().to_lowercase())
}

/// Should following `url` ask first?
pub fn needs_confirmation(app: App, url: &str) -> bool {
    let Some(host) = host_of(url) else {
        return false;
    };
    let same_site = window()
        .location()
        .hostname()
        .ok()
        .is_some_and(|h| h == host);
    !same_site
        && app.ui.with_untracked(|u| {
            u.external_link_warning
                && !u
                    .trusted_domains
                    .iter()
                    .any(|d| host == *d || host.ends_with(&format!(".{d}")))
        })
}

pub fn open_url(url: &str) {
    if crate::desktop::is_desktop() {
        crate::desktop::fire("open_external", serde_json::json!({ "url": url }));
    } else {
        let _ =
            window().open_with_url_and_target_and_features(url, "_blank", "noopener,noreferrer");
    }
}

#[component]
pub fn ExternalLinkDialog(url: String) -> impl IntoView {
    let app = crate::state::app();
    let host = host_of(&url).unwrap_or_default();
    let (u1, u2, h2) = (url.clone(), url.clone(), host.clone());
    view! {
        <div class="modal-backdrop" on:click=move |ev| if ev.target() == ev.current_target() { app.modal.set(Modal::None) }>
            <div class="modal small-modal" role="alertdialog" aria-modal="true" aria-labelledby="leave-title">
                <h2 id="leave-title">{t("Open a link to another site?")}</h2>
                <p class="muted link-preview">{url.clone()}</p>
                <div class="row-buttons">
                    <button class="button primary" on:click=move |_| { open_url(&u1); app.modal.set(Modal::None); }>{t("Open")}</button>
                    <button class="button" on:click=move |_| {
                        let h = h2.clone();
                        app.update_ui(move |u| if !u.trusted_domains.contains(&h) { u.trusted_domains.push(h) });
                        open_url(&u2);
                        app.modal.set(Modal::None);
                    }>{tf!("Always trust {host}", host = host)}</button>
                    <button class="button" on:click=move |_| app.modal.set(Modal::None)>{t("Cancel")}</button>
                </div>
            </div>
        </div>
    }
}

// ── Print and quote cards ───────────────────────────────────────────────────

/// Print the open article (or save it as PDF from the print dialog).
pub fn print() {
    let _ = document()
        .document_element()
        .map(|e| e.set_attribute("data-printing", ""));
    let _ = window().print();
    let _ = document()
        .document_element()
        .map(|e| e.remove_attribute("data-printing"));
}

/// Draw a quote on a card image and download it.
pub fn quote_card(app: App, quote: String, source: String) {
    let Ok(canvas) = document()
        .create_element("canvas")
        .map(|c| c.unchecked_into::<web_sys::HtmlCanvasElement>())
    else {
        return;
    };
    let (w, pad) = (1080.0_f64, 96.0_f64);
    let Some(ctx) = canvas
        .get_context("2d")
        .ok()
        .flatten()
        .and_then(|c| c.dyn_into::<web_sys::CanvasRenderingContext2d>().ok())
    else {
        return;
    };
    let dark = document()
        .document_element()
        .and_then(|e| e.get_attribute("data-theme"))
        .is_some_and(|t| t == "dark");
    let (bg, ink, muted) = if dark {
        ("#171715", "#ecebe6", "#908b82")
    } else {
        ("#fcfbf8", "#1c1b19", "#6f6a61")
    };
    // Wrap the quote into lines at 40px serif.
    ctx.set_font("40px Georgia, serif");
    let mut lines: Vec<String> = vec![];
    let mut line = String::new();
    for word in quote.split_whitespace() {
        let candidate = if line.is_empty() {
            word.to_string()
        } else {
            format!("{line} {word}")
        };
        let width = ctx
            .measure_text(&candidate)
            .map(|m| m.width())
            .unwrap_or(0.0);
        if width > w - 2.0 * pad && !line.is_empty() {
            lines.push(std::mem::take(&mut line));
            line = word.to_string();
        } else {
            line = candidate;
        }
        if lines.len() >= 18 {
            break;
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    let h = pad * 2.0 + lines.len() as f64 * 58.0 + 90.0;
    canvas.set_width(w as u32);
    canvas.set_height(h as u32);
    ctx.set_fill_style_str(bg);
    ctx.fill_rect(0.0, 0.0, w, h);
    ctx.set_fill_style_str(ink);
    ctx.set_font("40px Georgia, serif");
    for (i, l) in lines.iter().enumerate() {
        let _ = ctx.fill_text(l, pad, pad + 40.0 + i as f64 * 58.0);
    }
    ctx.set_fill_style_str(muted);
    ctx.set_font("26px system-ui, sans-serif");
    let _ = ctx.fill_text(&format!("— {source}"), pad, h - pad + 10.0);
    let Ok(data) = canvas.to_data_url_with_type("image/png") else {
        return;
    };
    let Ok(a) = document()
        .create_element("a")
        .map(|a| a.unchecked_into::<web_sys::HtmlAnchorElement>())
    else {
        return;
    };
    a.set_href(&data);
    a.set_download("lumen-quote.png");
    a.click();
    spawn_local(async move { app.toast(t("Quote card saved")) });
}

#[cfg(test)]
mod tests {
    use super::highlight;

    #[test]
    fn highlights_tokens() {
        let h = highlight("let x = \"a<b\"; // done\nfoo(42)", false);
        assert!(h.contains("<span class=\"tok-k\">let</span>"));
        assert!(
            h.contains("<span class=\"tok-s\">&quot;a&lt;b&quot;</span>")
                || h.contains("<span class=\"tok-s\">\"a&lt;b\"</span>")
        );
        assert!(h.contains("<span class=\"tok-c\">// done</span>"));
        assert!(h.contains("<span class=\"tok-f\">foo</span>"));
        assert!(h.contains("<span class=\"tok-n\">42</span>"));
        let py = highlight("# note\nx = 1", true);
        assert!(py.starts_with("<span class=\"tok-c\"># note</span>"));
    }
}
