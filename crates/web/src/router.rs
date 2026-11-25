//! URL routing with the History API, so every list (and the open entry) has a
//! shareable address and Back/Forward work:
//!
//! `/{view}` · `/{view}/feed/{id}` · `/{view}/folder/{id}` · `/starred` · `/later`
//! · `/history` · `/everything` · `/search/{query}`, each optionally followed
//! by `/entry/{id}`.

use leptos::prelude::*;
use lumen_types::{ViewType, encode_component};
use wasm_bindgen::{JsCast, prelude::Closure};

use crate::state::{App, Modal, Source};

fn view_from(s: &str) -> Option<ViewType> {
    ViewType::ALL.into_iter().find(|v| v.as_str() == s)
}

fn decode(s: &str) -> String {
    js_sys::decode_uri_component(s)
        .ok()
        .and_then(|v| v.as_string())
        .unwrap_or_else(|| s.to_string())
}

/// The path for the current state.
pub fn path_for(view: ViewType, source: &Source, entry: Option<i64>) -> String {
    let base = match source {
        Source::All if view == ViewType::Articles => "/".to_string(),
        Source::All => format!("/{}", view.as_str()),
        Source::Feed(id) => format!("/{}/feed/{id}", view.as_str()),
        Source::Folder(id) => format!("/{}/folder/{id}", view.as_str()),
        Source::Starred => "/starred".into(),
        Source::ReadLater => "/later".into(),
        Source::History => "/history".into(),
        Source::Everything => "/everything".into(),
        Source::Search(q) => format!("/search/{}", encode_component(q)),
        Source::List(id) => format!("/list/{id}"),
        Source::Inbox(id) => format!("/inbox/{id}"),
        Source::Smart(id) => format!("/smart/{id}"),
    };
    match entry {
        Some(id) if base == "/" => format!("/entry/{id}"),
        Some(id) => format!("{base}/entry/{id}"),
        None => base,
    }
}

/// Parse a path into (view, source, entry). Unknown paths mean "All articles".
pub fn parse(path: &str) -> (Option<ViewType>, Source, Option<i64>) {
    let parts: Vec<&str> = path
        .trim_matches('/')
        .split('/')
        .filter(|p| !p.is_empty())
        .collect();
    let (main, entry) = match parts.iter().position(|p| *p == "entry") {
        Some(i) => (&parts[..i], parts.get(i + 1).and_then(|e| e.parse().ok())),
        None => (&parts[..], None),
    };
    let (view, source) = match main {
        [] => (None, Source::All),
        ["starred"] => (None, Source::Starred),
        ["later"] => (None, Source::ReadLater),
        ["history"] => (None, Source::History),
        ["everything"] => (None, Source::Everything),
        ["search", q] => (None, Source::Search(decode(q))),
        ["list", id] => (None, id.parse().map(Source::List).unwrap_or(Source::All)),
        ["inbox", id] => (None, id.parse().map(Source::Inbox).unwrap_or(Source::All)),
        ["smart", id] => (None, id.parse().map(Source::Smart).unwrap_or(Source::All)),
        [v] => (view_from(v), Source::All),
        [v, "feed", id] => (
            view_from(v),
            id.parse().map(Source::Feed).unwrap_or(Source::All),
        ),
        [v, "folder", id] => (
            view_from(v),
            id.parse().map(Source::Folder).unwrap_or(Source::All),
        ),
        _ => (None, Source::All),
    };
    (view, source, entry)
}

fn apply(app: App, path: &str) {
    let (view, source, entry) = parse(path);
    if let Some(v) = view {
        app.view.set(v);
    }
    let changed = app.source.get_untracked() != source;
    if changed {
        app.source.set(source);
    }
    if changed || app.entries.with_untracked(|l| l.is_empty()) {
        app.reload_entries();
    }
    match entry {
        Some(id) => {
            app.selected.set(Some(id));
            app.ensure_cached(id);
            if app.is_wide_untracked() {
                app.modal.set(Modal::Peek);
            }
        }
        None => {
            app.selected.set(None);
            if app.modal.get_untracked() == Modal::Peek {
                app.modal.set(Modal::None);
            }
        }
    }
}

pub fn install(app: App) {
    let applying = StoredValue::new(true);
    let initial = window().location().pathname().unwrap_or_default();
    // `/ai` and `/ai/{session}`: the full-page chat (links in AI reports).
    if let Some(rest) = initial
        .strip_prefix("/ai")
        .filter(|r| r.is_empty() || r.starts_with('/'))
    {
        app.ai.chat.set(crate::ai::ChatView::Full);
        app.ai.reload_sessions();
        if let Ok(id) = rest.trim_matches('/').parse::<i64>() {
            app.ai.open_session(id);
        }
        apply(app, "/");
    } else {
        apply(app, &initial);
    }
    applying.set_value(false);

    // State → URL.
    Effect::new(move |prev: Option<(ViewType, Source)>| {
        let view = app.view.get();
        let source = app.source.get();
        // In wide lists an entry is only "open" while quick look shows it.
        let entry = app
            .selected
            .get()
            .filter(|_| !app.is_wide() || app.modal.get() == Modal::Peek);
        let path = path_for(view, &source, entry);
        let current = window().location().pathname().unwrap_or_default();
        if !applying.get_value()
            && path != current
            && let Ok(history) = window().history()
        {
            // Opening entries replaces the history entry; changing lists pushes.
            let same_list = prev
                .as_ref()
                .is_some_and(|(v, s)| *v == view && *s == source);
            let _ = if same_list {
                history.replace_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(&path))
            } else {
                history.push_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(&path))
            };
        }
        (view, source)
    });

    // URL → state (Back / Forward).
    let on_pop = Closure::<dyn FnMut(web_sys::Event)>::new(move |_| {
        applying.set_value(true);
        let path = window().location().pathname().unwrap_or_default();
        apply(app, &path);
        applying.set_value(false);
    });
    let _ = window().add_event_listener_with_callback("popstate", on_pop.as_ref().unchecked_ref());
    on_pop.forget();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        for (view, source, entry) in [
            (ViewType::Articles, Source::All, None),
            (ViewType::Pictures, Source::All, Some(7)),
            (ViewType::Articles, Source::Feed(3), Some(42)),
            (ViewType::Social, Source::Folder(9), None),
            (ViewType::Articles, Source::Starred, Some(1)),
            (ViewType::Articles, Source::Everything, None),
            (ViewType::Articles, Source::List(4), Some(9)),
            (ViewType::Articles, Source::Inbox(2), None),
            (ViewType::Articles, Source::Smart(5), None),
        ] {
            let p = path_for(view, &source, entry);
            let (v, s, e) = parse(&p);
            assert_eq!(
                (v.unwrap_or(ViewType::Articles), s, e),
                (view, source, entry),
                "{p}"
            );
        }
        assert_eq!(
            path_for(ViewType::Articles, &Source::Folder(3), Some(42)),
            "/articles/folder/3/entry/42"
        );
        assert_eq!(parse("/nonsense/path").1, Source::All);
    }
}
