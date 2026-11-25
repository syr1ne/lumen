//! Spotlight: highlight words or patterns in titles, excerpts and articles.
//! Uses the browser's RegExp (no regex engine in the WASM bundle).

use std::cell::RefCell;

use js_sys::RegExp;
use lumen_types::Spotlight;
use wasm_bindgen::JsCast;

/// Compiled rules for the current settings: (settings, [(regexp, colour)]).
type Compiled = (Vec<Spotlight>, Vec<(RegExp, String)>);

thread_local! {
    static COMPILED: RefCell<Compiled> = const { RefCell::new((Vec::new(), Vec::new())) };
}

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if r"\^$.|?*+()[]{}/-".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Check a pattern; `Err` has the browser's message.
pub fn validate(rule: &Spotlight) -> Result<(), String> {
    if !rule.regex {
        return Ok(());
    }
    let ok = js_sys::Function::new_with_args(
        "p, f",
        "try { new RegExp(p, f); return ''; } catch (e) { return String(e.message); }",
    )
    .call2(
        &wasm_bindgen::JsValue::NULL,
        &rule.pattern.as_str().into(),
        &"g".into(),
    )
    .ok()
    .and_then(|v| v.as_string())
    .unwrap_or_default();
    if ok.is_empty() { Ok(()) } else { Err(ok) }
}

fn compile(rules: &[Spotlight]) -> Vec<(RegExp, String)> {
    rules
        .iter()
        .filter(|r| r.enabled && !r.pattern.trim().is_empty() && validate(r).is_ok())
        .map(|r| {
            let src = if r.regex {
                r.pattern.clone()
            } else {
                escape(r.pattern.trim())
            };
            let flags = if r.case_sensitive { "gu" } else { "giu" };
            (RegExp::new(&src, flags), r.color.clone())
        })
        .collect()
}

fn with_rules<T>(rules: &[Spotlight], f: impl FnOnce(&[(RegExp, String)]) -> T) -> T {
    COMPILED.with(|c| {
        let mut c = c.borrow_mut();
        if c.0 != rules {
            *c = (rules.to_vec(), compile(rules));
        }
        f(&c.1)
    })
}

/// Split `text` into (segment, colour) pieces; earlier rules win overlaps.
pub fn segments(rules: &[Spotlight], text: &str) -> Vec<(String, Option<String>)> {
    if rules.is_empty() || text.is_empty() {
        return vec![(text.to_string(), None)];
    }
    // Character ranges (UTF-16 indexes from JS) → colours.
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut marks: Vec<Option<String>> = vec![None; units.len()];
    with_rules(rules, |compiled| {
        for (re, color) in compiled {
            re.set_last_index(0);
            let mut guard = 0;
            while let Some(m) = re.exec(text) {
                let start = js_sys::Reflect::get(&m, &"index".into())
                    .ok()
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0) as usize;
                let len = String::from(m.get(0)).encode_utf16().count();
                if len == 0 {
                    re.set_last_index(re.last_index() + 1);
                } else {
                    for slot in marks.iter_mut().skip(start).take(len) {
                        if slot.is_none() {
                            *slot = Some(color.clone());
                        }
                    }
                }
                guard += 1;
                if guard > 500 {
                    break;
                }
            }
        }
    });
    let mut out: Vec<(String, Option<String>)> = vec![];
    let mut i = 0;
    while i < units.len() {
        let c = marks[i].clone();
        let mut j = i;
        while j < units.len() && marks[j] == c {
            j += 1;
        }
        out.push((String::from_utf16_lossy(&units[i..j]), c));
        i = j;
    }
    out
}

/// Wrap matches in text nodes under `root` with `<mark class="spot">`.
pub fn highlight_dom(rules: &[Spotlight], root: &web_sys::Element) {
    if rules
        .iter()
        .all(|r| !r.enabled || r.pattern.trim().is_empty())
    {
        return;
    }
    let doc = leptos::prelude::document();
    let mut stack: Vec<web_sys::Node> = vec![root.clone().into()];
    let mut texts: Vec<web_sys::Text> = vec![];
    while let Some(n) = stack.pop() {
        let kids = n.child_nodes();
        for i in 0..kids.length() {
            let Some(k) = kids.item(i) else { continue };
            if let Some(t) = k.dyn_ref::<web_sys::Text>() {
                texts.push(t.clone());
            } else if let Some(el) = k.dyn_ref::<web_sys::Element>() {
                let tag = el.tag_name().to_ascii_lowercase();
                if !matches!(tag.as_str(), "script" | "style" | "code" | "pre" | "mark") {
                    stack.push(k);
                }
            }
        }
    }
    for t in texts {
        let text = t.data();
        let segs = segments(rules, &text);
        if segs.len() == 1 && segs[0].1.is_none() {
            continue;
        }
        let Some(parent) = t.parent_node() else {
            continue;
        };
        for (s, color) in segs {
            let node: web_sys::Node = match color {
                Some(c) => {
                    let Ok(m) = doc.create_element("mark") else {
                        continue;
                    };
                    m.set_class_name("spot");
                    let _ = m.set_attribute("style", &format!("--spot:{c}"));
                    m.set_text_content(Some(&s));
                    m.into()
                }
                None => doc.create_text_node(&s).into(),
            };
            let _ = parent.insert_before(&node, Some(&t));
        }
        let _ = parent.remove_child(&t);
    }
}

pub const COLORS: [&str; 10] = [
    "#f59e0b", "#ef4444", "#ec4899", "#a855f7", "#6366f1", "#0ea5e9", "#14b8a6", "#22c55e",
    "#84cc16", "#78716c",
];

use leptos::prelude::*;

/// Text with Spotlight matches marked.
#[component]
pub fn Spot(text: String) -> impl IntoView {
    let rules = crate::state::app()
        .ui
        .with_untracked(|u| u.spotlights.clone());
    segments(&rules, &text)
        .into_iter()
        .map(|(s, c)| match c {
            Some(c) => {
                view! { <mark class="spot" style=format!("--spot:{c}")>{s}</mark> }.into_any()
            }
            None => s.into_any(),
        })
        .collect_view()
}
