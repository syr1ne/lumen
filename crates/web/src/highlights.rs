//! Highlights in the reader: marking saved passages in the article, and
//! capturing a selection with a little context around it.

use lumen_types::Highlight;
use wasm_bindgen::JsCast;

/// Characters of context kept before and after a passage.
const CONTEXT: usize = 32;

fn text_nodes(root: &web_sys::Element) -> Vec<web_sys::Text> {
    let mut out = vec![];
    let mut stack: Vec<web_sys::Node> = vec![root.clone().into()];
    // Depth-first, in document order.
    while let Some(n) = stack.pop() {
        let kids = n.child_nodes();
        for i in (0..kids.length()).rev() {
            let Some(k) = kids.item(i) else { continue };
            if let Some(el) = k.dyn_ref::<web_sys::Element>() {
                let tag = el.tag_name().to_ascii_lowercase();
                if matches!(tag.as_str(), "script" | "style") {
                    continue;
                }
                stack.push(k);
            } else if k.node_type() == web_sys::Node::TEXT_NODE {
                stack.push(k);
            }
        }
        if let Some(t) = n.dyn_ref::<web_sys::Text>() {
            out.push(t.clone());
        }
    }
    out
}

/// Whitespace-collapsed UTF-16 text with a map back to original positions.
fn normalize(units: &[u16]) -> (Vec<u16>, Vec<usize>) {
    let mut out = Vec::with_capacity(units.len());
    let mut map = Vec::with_capacity(units.len());
    let mut space = false;
    for (i, &u) in units.iter().enumerate() {
        let ws = char::from_u32(u as u32).is_some_and(char::is_whitespace);
        if ws {
            if !space {
                out.push(b' ' as u16);
                map.push(i);
            }
            space = true;
        } else {
            out.push(u);
            map.push(i);
            space = false;
        }
    }
    (out, map)
}

fn norm_str(s: &str) -> Vec<u16> {
    normalize(&s.trim().encode_utf16().collect::<Vec<_>>()).0
}

/// Where a highlight is in `full` (normalised), best context match first.
fn locate(full: &[u16], h: &Highlight) -> Option<(usize, usize)> {
    let needle = norm_str(&h.text);
    if needle.is_empty() || needle.len() > full.len() {
        return None;
    }
    // Context keeps its edge spaces (they're part of the match).
    let prefix = normalize(&h.prefix.encode_utf16().collect::<Vec<_>>()).0;
    let suffix = normalize(&h.suffix.encode_utf16().collect::<Vec<_>>()).0;
    let mut best: Option<(usize, usize)> = None;
    for start in 0..=full.len() - needle.len() {
        if full[start..start + needle.len()] != needle[..] {
            continue;
        }
        let end = start + needle.len();
        let before = full[..start]
            .iter()
            .rev()
            .zip(prefix.iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        let after = full[end..]
            .iter()
            .zip(suffix.iter())
            .take_while(|(a, b)| a == b)
            .count();
        let score = before + after;
        if best.is_none_or(|(_, s)| score > s) {
            best = Some((start, score));
        }
    }
    best.map(|(s, _)| (s, s + needle.len()))
}

/// Remove the marks this module added.
fn unwrap_marks(root: &web_sys::Element) {
    let Ok(marks) = root.query_selector_all("mark.hl") else {
        return;
    };
    for i in 0..marks.length() {
        let Some(m) = marks.item(i) else { continue };
        let Some(parent) = m.parent_node() else {
            continue;
        };
        while let Some(c) = m.first_child() {
            let _ = parent.insert_before(&c, Some(&m));
        }
        let _ = parent.remove_child(&m);
    }
    root.normalize();
}

/// Mark the highlights in the article (again: old marks are removed first).
pub fn apply(root: &web_sys::Element, list: &[Highlight]) {
    unwrap_marks(root);
    for h in list {
        let nodes = text_nodes(root);
        let mut units: Vec<u16> = vec![];
        let mut starts = vec![];
        for t in &nodes {
            starts.push(units.len());
            units.extend(t.data().encode_utf16());
        }
        let (full, map) = normalize(&units);
        let Some((s, e)) = locate(&full, h) else {
            continue;
        };
        let (start, end) = (map[s], map[e - 1] + 1);
        for (t, &node_start) in nodes.iter().zip(&starts) {
            let len = t.length() as usize;
            let node_end = node_start + len;
            if node_end <= start || node_start >= end {
                continue;
            }
            let a = start.saturating_sub(node_start);
            let b = (end - node_start).min(len);
            if a >= b {
                continue;
            }
            let mut target = t.clone();
            if a > 0 {
                let Ok(rest) = target.split_text(a as u32) else {
                    continue;
                };
                target = rest;
            }
            if b - a < target.length() as usize {
                let _ = target.split_text((b - a) as u32);
            }
            if target.data().trim().is_empty() && b - a < len {
                continue;
            }
            let Some(parent) = target.parent_node() else {
                continue;
            };
            let Ok(mark) = leptos::prelude::document().create_element("mark") else {
                continue;
            };
            mark.set_class_name(&format!("hl hl-{}", h.color));
            let _ = mark.set_attribute("data-hl", &h.id.to_string());
            let _ = parent.insert_before(&mark, Some(&target));
            let _ = mark.append_child(&target);
        }
    }
}

/// The selected text with up to 32 characters before and after it, within
/// `root`.
pub fn capture(root: &web_sys::Element, range: &web_sys::Range) -> (String, String, String) {
    let text = range.to_string().as_string().unwrap_or_default();
    let ctx = |r: Option<web_sys::Range>| -> String {
        r.and_then(|r| r.to_string().as_string())
            .unwrap_or_default()
    };
    let before = leptos::prelude::document()
        .create_range()
        .ok()
        .and_then(|r| {
            r.select_node_contents(root).ok()?;
            r.set_end(&range.start_container().ok()?, range.start_offset().ok()?)
                .ok()?;
            Some(r)
        });
    let after = leptos::prelude::document()
        .create_range()
        .ok()
        .and_then(|r| {
            r.select_node_contents(root).ok()?;
            r.set_start(&range.end_container().ok()?, range.end_offset().ok()?)
                .ok()?;
            Some(r)
        });
    let before = ctx(before);
    let after = ctx(after);
    let prefix: String = {
        let c: Vec<char> = before.chars().collect();
        c[c.len().saturating_sub(CONTEXT)..].iter().collect()
    };
    let suffix: String = after.chars().take(CONTEXT).collect();
    (text.trim().to_string(), prefix, suffix)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(text: &str, prefix: &str, suffix: &str) -> Highlight {
        Highlight {
            id: 1,
            entry_id: 1,
            text: text.into(),
            prefix: prefix.into(),
            suffix: suffix.into(),
            note: String::new(),
            color: "yellow".into(),
            created_at: 0,
            updated_at: 0,
        }
    }

    #[test]
    fn finds_the_right_occurrence_despite_whitespace() {
        let full = normalize(
            &"the cat sat.\n\n  The cat ran."
                .encode_utf16()
                .collect::<Vec<_>>(),
        )
        .0;
        // Second "cat", picked by its context.
        let (s, e) = locate(&full, &h("cat", "The ", " ran")).unwrap();
        assert_eq!(String::from_utf16_lossy(&full[s..e]), "cat");
        assert!(s > 10);
        let (s, _) = locate(&full, &h("sat. The", "", "")).unwrap();
        assert_eq!(s, 8);
        assert!(locate(&full, &h("dog", "", "")).is_none());
    }
}
