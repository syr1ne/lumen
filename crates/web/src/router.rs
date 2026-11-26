//! URL routing with the History API, so every list (and the open entry) has a
//! shareable address and Back/Forward work:
//!
//! `/{view}` · `/{view}/feed/{id}` · `/{view}/folder/{id}` · `/starred` · `/later`
//! · `/history` · `/everything` · `/list/{id}` · `/inbox/{id}` · `/smart/{id}`,
//! each optionally followed by `/search/{query}` (a search of that list) and
//! then by `/entry/{id}`. All articles is `/`, so its search is `/search/{query}`.

use leptos::prelude::*;
use lumen_types::{ViewType, decode_component, encode_component};
use wasm_bindgen::{JsCast, prelude::Closure};

use crate::state::{App, Modal, Source, normalize_search};

/// What an address shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Route {
    /// `None` when the address doesn't name a view.
    pub view: Option<ViewType>,
    pub source: Source,
    pub search: Option<String>,
    pub entry: Option<i64>,
}

fn view_from(s: &str) -> Option<ViewType> {
    ViewType::ALL.into_iter().find(|v| v.as_str() == s)
}

fn decode(s: &str) -> String {
    decode_component(s).unwrap_or_else(|| s.to_string())
}

/// The path for the current state.
pub fn path_for(
    view: ViewType,
    source: &Source,
    search: Option<&str>,
    entry: Option<i64>,
) -> String {
    let mut path = match source {
        Source::All if view == ViewType::Articles => String::new(),
        Source::All => format!("/{}", view.as_str()),
        Source::Feed(id) => format!("/{}/feed/{id}", view.as_str()),
        Source::Folder(id) => format!("/{}/folder/{id}", view.as_str()),
        Source::Starred => "/starred".into(),
        Source::ReadLater => "/later".into(),
        Source::History => "/history".into(),
        Source::Everything => "/everything".into(),
        Source::List(id) => format!("/list/{id}"),
        Source::Inbox(id) => format!("/inbox/{id}"),
        Source::Smart(id) => format!("/smart/{id}"),
    };
    if let Some(q) = search {
        path.push_str(&format!("/search/{}", encode_component(q)));
    }
    if let Some(id) = entry {
        path.push_str(&format!("/entry/{id}"));
    }
    if path.is_empty() { "/".into() } else { path }
}

/// Parse a path. Unknown paths mean "All articles".
pub fn parse(path: &str) -> Route {
    let mut parts: Vec<&str> = path
        .trim_matches('/')
        .split('/')
        .filter(|p| !p.is_empty())
        .collect();
    // Read from the end: the search words may be any text, even "entry".
    let mut take_suffix = |marker: &str| match parts.as_slice() {
        [.., m, value] if *m == marker => {
            let value = value.to_string();
            parts.truncate(parts.len() - 2);
            Some(value)
        }
        _ => None,
    };
    let entry = take_suffix("entry").and_then(|id| id.parse().ok());
    let search = take_suffix("search").and_then(|q| normalize_search(&decode(&q)));
    let (view, source) = match parts.as_slice() {
        [] => (None, Source::All),
        ["starred"] => (None, Source::Starred),
        ["later"] => (None, Source::ReadLater),
        ["history"] => (None, Source::History),
        ["everything"] => (None, Source::Everything),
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
    Route {
        view,
        source,
        search,
        entry,
    }
}

fn apply(app: App, path: &str) {
    let Route {
        view,
        source,
        search,
        entry,
    } = parse(path);
    if let Some(v) = view {
        app.view.set(v);
    }
    let mut changed = false;
    if app.source.get_untracked() != source {
        app.source.set(source);
        changed = true;
    }
    if app.search.get_untracked() != search {
        app.search.set(search);
        changed = true;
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
    Effect::new(move |prev: Option<(ViewType, Source, Option<String>)>| {
        let view = app.view.get();
        let source = app.source.get();
        let search = app.search.get();
        // In wide lists an entry is only "open" while quick look shows it.
        let entry = app
            .selected
            .get()
            .filter(|_| !app.is_wide() || app.modal.get() == Modal::Peek);
        let path = path_for(view, &source, search.as_deref(), entry);
        let current = window().location().pathname().unwrap_or_default();
        if !applying.get_value()
            && path != current
            && let Ok(history) = window().history()
        {
            // Opening entries replaces the history entry; changing lists pushes.
            let same_list = prev
                .as_ref()
                .is_some_and(|(v, s, q)| *v == view && *s == source && *q == search);
            let _ = if same_list {
                history.replace_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(&path))
            } else {
                history.push_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(&path))
            };
        }
        (view, source, search)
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
        let q = Some("rust & co/2");
        for (view, source, search, entry) in [
            (ViewType::Articles, Source::All, None, None),
            (ViewType::Pictures, Source::All, None, Some(7)),
            (ViewType::Articles, Source::Feed(3), None, Some(42)),
            (ViewType::Social, Source::Folder(9), None, None),
            (ViewType::Articles, Source::Starred, None, Some(1)),
            (ViewType::Articles, Source::Everything, None, None),
            (ViewType::Articles, Source::List(4), None, Some(9)),
            (ViewType::Articles, Source::Inbox(2), None, None),
            (ViewType::Articles, Source::Smart(5), None, None),
            // Searches keep the list they search.
            (ViewType::Articles, Source::All, q, None),
            (ViewType::Videos, Source::All, q, Some(3)),
            (ViewType::Articles, Source::Feed(3), q, Some(42)),
            (ViewType::Social, Source::Folder(9), q, None),
            (ViewType::Articles, Source::ReadLater, q, None),
            (ViewType::Articles, Source::Everything, q, Some(5)),
            (ViewType::Articles, Source::Smart(5), q, None),
            // Words that look like the address's own markers.
            (ViewType::Articles, Source::History, Some("entry"), None),
            (ViewType::Articles, Source::Starred, Some("search"), Some(8)),
        ] {
            let p = path_for(view, &source, search, entry);
            let r = parse(&p);
            assert_eq!(
                (
                    r.view.unwrap_or(ViewType::Articles),
                    r.source,
                    r.search.as_deref(),
                    r.entry
                ),
                (view, source, search, entry),
                "{p}"
            );
        }
        assert_eq!(
            path_for(ViewType::Articles, &Source::Folder(3), None, Some(42)),
            "/articles/folder/3/entry/42"
        );
        assert_eq!(
            path_for(ViewType::Articles, &Source::Feed(3), Some("a b"), None),
            "/articles/feed/3/search/a%20b"
        );
        assert_eq!(path_for(ViewType::Articles, &Source::All, None, None), "/");
        assert_eq!(parse("/nonsense/path").source, Source::All);
        // Older search links search All articles; blank searches are none.
        assert_eq!(parse("/search/rust").search.as_deref(), Some("rust"));
        assert_eq!(parse("/starred/search/%20").search, None);
    }
}
