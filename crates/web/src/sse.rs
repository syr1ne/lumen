//! Live updates from `GET /api/events` (Server-Sent Events).

use leptos::prelude::*;
use lumen_types::Event;
use wasm_bindgen::{JsCast, prelude::Closure};

use crate::{
    i18n::t,
    state::{App, Source},
};

/// Connect and keep the connection for the app's lifetime. The browser's
/// `EventSource` reconnects by itself; on reconnect we resync everything.
pub fn connect(app: App) {
    let Ok(es) = web_sys::EventSource::new("/api/events") else {
        app.error(t("Live updates unavailable"));
        return;
    };

    let on_message =
        Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |ev: web_sys::MessageEvent| {
            let Some(data) = ev.data().as_string() else {
                return;
            };
            match serde_json::from_str::<Event>(&data) {
                Ok(event) => handle(app, event),
                Err(_) if ev.type_() == "resync" => resync(app),
                Err(_) => {}
            }
        });
    for kind in [
        "entries_added",
        "feed_updated",
        "feed_error",
        "unread_changed",
        "tree_changed",
        "refresh_started",
        "refresh_finished",
        "notification",
        "inbox_updated",
        "collections_changed",
        "chat_message",
        "chat_sessions_changed",
        "ai_changed",
        "resync",
    ] {
        let _ = es.add_event_listener_with_callback(kind, on_message.as_ref().unchecked_ref());
    }
    on_message.forget();

    let on_open = Closure::<dyn FnMut()>::new(move || {
        // Skip the initial open; only resync after a reconnect.
        if !app.connected.get_untracked() {
            resync(app);
            app.connected.set(true);
        }
    });
    es.set_onopen(Some(on_open.as_ref().unchecked_ref()));
    on_open.forget();

    let on_error = Closure::<dyn FnMut()>::new(move || {
        if app.connected.get_untracked() {
            app.connected.set(false);
        }
    });
    es.set_onerror(Some(on_error.as_ref().unchecked_ref()));
    on_error.forget();

    // Keep it alive (dropped EventSources close).
    std::mem::forget(es);
}

fn resync(app: App) {
    app.reload_tree();
    app.reload_entries();
}

fn handle(app: App, event: Event) {
    match event {
        Event::EntriesAdded { feed_id, entry_ids } => {
            app.reload_tree_soon();
            if belongs_to_current_list(app, feed_id) {
                if app.entries.with_untracked(|e| e.is_empty()) && app.loaded_once.get_untracked() {
                    // Empty list: just show them.
                    app.reload_entries();
                } else {
                    app.pending_new.update(|n| *n += entry_ids.len());
                }
            }
        }
        Event::FeedUpdated { .. }
        | Event::FeedError { .. }
        | Event::UnreadChanged
        | Event::TreeChanged => {
            app.reload_tree_soon();
        }
        Event::RefreshStarted { .. } => {}
        Event::RefreshFinished { .. } => app.reload_tree_soon(),
        Event::InboxUpdated { inbox_id } => {
            app.reload_collections();
            if app.source.get_untracked() == Source::Inbox(inbox_id)
                && app.search.with_untracked(Option::is_none)
            {
                app.pending_new.update(|n| *n += 1);
            }
        }
        Event::CollectionsChanged => app.reload_collections(),
        Event::Notification {
            entry_id,
            title,
            body,
            ..
        } => {
            crate::notifications::show(app, entry_id, &title, body.as_deref());
        }
        Event::AiChanged => app.ai.load(),
        Event::ChatMessage { message } => app.ai.on_message(*message),
        Event::ChatSessionsChanged => app.ai.reload_sessions(),
    }
}

/// Whether new entries of this feed belong in the list on screen (search
/// results take no new entries).
fn belongs_to_current_list(app: App, feed_id: i64) -> bool {
    if app.search.with_untracked(Option::is_some) {
        return false;
    }
    let Some(feed) = app.feed(feed_id) else {
        return true;
    };
    match app.source.get_untracked() {
        Source::All => feed.view_type == app.view.get_untracked(),
        Source::Feed(id) => id == feed_id,
        Source::Folder(id) => {
            feed.view_type == app.view.get_untracked()
                && feed.folder_id.is_some_and(|f| {
                    app.tree
                        .with_untracked(|t| crate::state::is_within(t, id, f))
                })
        }
        _ => false,
    }
}
