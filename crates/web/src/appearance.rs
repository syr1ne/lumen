//! Appearance preferences applied to the page: accent colour, scale and
//! fonts, article typography, motion, cursor, dialog overlay, custom CSS
//! and the date format.

use leptos::prelude::*;
use lumen_types::{ReaderWidth, UiSettings};
use wasm_bindgen::JsCast;

use crate::state::App;

/// Reader toolbar buttons that can be hidden: (action id, label).
pub const TOOLBAR: [(&str, &str); 15] = [
    ("star", "Star"),
    ("later", "Read later"),
    ("read", "Mark read / unread"),
    ("full_text", "Full text"),
    ("website", "View website"),
    ("gallery", "Image gallery"),
    ("summary", "AI summary"),
    ("read_aloud", "Read aloud"),
    ("translate", "Translate"),
    ("prev", "Previous entry"),
    ("next", "Next entry"),
    ("copy_link", "Copy link"),
    ("save", "Save to…"),
    ("share", "Share"),
    ("open", "Open in browser"),
];

/// Accent presets: (light theme, dark theme).
pub const ACCENTS: [(&str, &str, &str); 8] = [
    ("orange", "#c2410c", "#fb923c"),
    ("blue", "#1d4ed8", "#60a5fa"),
    ("green", "#15803d", "#4ade80"),
    ("purple", "#7e22ce", "#c084fc"),
    ("pink", "#be185d", "#f472b6"),
    ("red", "#b91c1c", "#f87171"),
    ("yellow", "#a16207", "#facc15"),
    ("gray", "#52525b", "#a1a1aa"),
];

thread_local! {
    static DATE_FORMAT: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// The date format preference (`""`, `ymd`, `dmy`, `mdy`).
pub fn date_format() -> String {
    DATE_FORMAT.with(|d| d.borrow().clone())
}

fn font_stack(name: &str, fallback: &str) -> Option<String> {
    match name {
        "" => None,
        "serif" => Some("\"Iowan Old Style\", Charter, Georgia, serif".into()),
        "sans" => Some(
            "\"Inter var\", Inter, ui-sans-serif, system-ui, -apple-system, \"Segoe UI\", sans-serif"
                .into(),
        ),
        "mono" => Some("ui-monospace, \"SF Mono\", Menlo, Consolas, monospace".into()),
        // The server only accepts letters, digits, spaces and - _ .
        custom => Some(format!("\"{custom}\", {fallback}")),
    }
}

fn apply(u: &UiSettings) {
    let Some(root) = document()
        .document_element()
        .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok())
    else {
        return;
    };
    let style = root.style();
    let set = |k: &str, v: Option<String>| {
        let _ = match v {
            Some(v) => style.set_property(k, &v),
            None => style.remove_property(k).map(|_| ()),
        };
    };
    let accent = match u.accent_color.as_str() {
        "" => None,
        hex if hex.starts_with('#') => Some((hex.to_string(), hex.to_string())),
        name => ACCENTS
            .iter()
            .find(|(n, _, _)| *n == name)
            .map(|(_, l, d)| (l.to_string(), d.to_string())),
    };
    match accent {
        Some((light, dark)) => {
            set("--accent", Some(format!("light-dark({light}, {dark})")));
            set(
                "--accent-soft",
                Some("color-mix(in srgb, var(--accent) 16%, var(--surface))".into()),
            );
            set(
                "--selected",
                Some("color-mix(in srgb, var(--accent) 13%, transparent)".into()),
            );
            set("--accent-ink", Some("light-dark(#ffffff, #111111)".into()));
        }
        None => {
            for k in ["--accent", "--accent-soft", "--selected", "--accent-ink"] {
                set(k, None);
            }
        }
    }
    set(
        "zoom",
        ((u.ui_scale - 1.0).abs() > 0.01).then(|| format!("{}", u.ui_scale)),
    );
    set(
        "--ui",
        font_stack(&u.ui_font, "ui-sans-serif, system-ui, sans-serif"),
    );
    set("--read", font_stack(&u.reader_font, "Georgia, serif"));
    set("--read-size", Some(format!("{}px", u.reader_font_size)));
    set("--read-lh", Some(format!("{}", u.reader_line_height)));
    // Article column width, with the title growing a little alongside so
    // the header keeps its proportions. Phones override both in CSS.
    let (measure, title) = match u.reader_width {
        ReaderWidth::Standard => (None, None),
        ReaderWidth::Wide => (Some("84ch"), Some("34px")),
        ReaderWidth::Wider => (Some("100ch"), Some("36px")),
        ReaderWidth::Full => (Some("100%"), Some("38px")),
    };
    set("--measure", measure.map(Into::into));
    set("--title-size", title.map(Into::into));
    let attr = |k: &str, on: bool, v: &str| {
        let _ = if on {
            root.set_attribute(k, v)
        } else {
            root.remove_attribute(k)
        };
    };
    attr(
        "data-reader-color",
        u.reader_text_color != "default",
        &u.reader_text_color,
    );
    attr("data-reduce-motion", u.reduce_motion, "");
    attr("data-pointer", u.pointer_cursor, "");
    attr("data-no-overlay", !u.modal_overlay, "");
    attr("data-code-plain", !u.code_highlight, "");
    // Layout side: CSS mirrors the panes and corner tools for "right".
    let _ = root.set_attribute("data-side", u.layout_side.as_str());
    crate::util::save_pref("layout_side", u.layout_side.as_str());

    // Custom CSS in its own <style> element.
    let doc = document();
    let el = doc.get_element_by_id("lumen-custom-css").or_else(|| {
        let s = doc.create_element("style").ok()?;
        s.set_id("lumen-custom-css");
        doc.head()?.append_child(&s).ok()?;
        Some(s)
    });
    // Hidden toolbar buttons come first so custom CSS can still override.
    let mut css: String = u
        .toolbar_hidden
        .iter()
        .filter(|a| TOOLBAR.iter().any(|(id, _)| id == &a.as_str()))
        .map(|a| format!(".reader-bar [data-action=\"{a}\"]{{display:none}}\n"))
        .collect();
    css.push_str(&u.custom_css);
    if let Some(el) = el
        && el.text_content().unwrap_or_default() != css
    {
        el.set_text_content(Some(&css));
    }
    DATE_FORMAT.with(|d| *d.borrow_mut() = u.date_format.clone());
}

pub fn install(app: App) {
    Effect::new(move |_| app.ui.with(apply));
}
