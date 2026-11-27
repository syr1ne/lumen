//! Live updates: `GET /api/v1/events` is a Server-Sent Events stream of the
//! signed-in user's events.
//!
//! Events fan out through an in-process broadcast channel. With several
//! server replicas this would move to Postgres LISTEN/NOTIFY; one process is
//! the supported setup for now.

use std::{convert::Infallible, sync::Arc, time::Duration};

use axum::{
    extract::State,
    response::sse::{Event as SseEvent, KeepAlive, Sse},
};
use futures::{Stream, StreamExt};
use serde::Serialize;
use tokio::sync::{broadcast, watch};
use tokio_stream::wrappers::{BroadcastStream, errors::BroadcastStreamRecvError};
use utoipa::ToSchema;

use crate::{AppState, auth::CurrentUser};

/// Something changed for a user. Clients refetch what the event names;
/// events carry ids, not data.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    /// A refresh stored new entries in a feed the user follows.
    EntriesAdded { feed_id: i64, count: usize },
    /// Read / starred / read-later state changed (possibly on another device).
    EntriesChanged { ids: Vec<i64> },
    /// Many entries changed at once (mark all as read); refetch lists and counts.
    EntriesBulkChanged,
    /// Subscriptions or folders were added, changed or removed.
    LibraryChanged,
    /// A feed's fetch status (title, error) changed.
    FeedUpdated { feed_id: i64 },
    /// A re-fetch this user asked for finished: how many new entries it
    /// stored, or why it failed.
    FeedRefreshed {
        feed_id: i64,
        /// New entries stored (0 when the feed had nothing new).
        new_entries: Option<usize>,
        /// Why the fetch failed, when it did.
        error: Option<String>,
    },
    /// The account's UI preferences were saved (possibly on another device);
    /// clients holding an older `version` load them again.
    PreferencesChanged { version: i64 },
    /// Where the user is in an entry's audio or video changed (possibly on
    /// another device): load that entry's playback again.
    PlaybackChanged { entry_id: i64 },
    /// Many entries' playback changed at once: load recent playback again.
    PlaybackBulkChanged,
    /// A highlight in this entry was added, changed or deleted (possibly on
    /// another device): load its highlights, and the Highlights view, again.
    HighlightsChanged { entry_id: i64 },
    /// A rule with a "notify" action matched a new entry. Open clients show
    /// it; browsers that turned push on also get it as a Web Push (see
    /// `push`).
    Notify {
        entry_id: i64,
        feed_id: i64,
        title: Option<String>,
        /// The user's title for the feed.
        feed_title: String,
    },
    /// Hidden feeds were unlocked or locked, or their password changed
    /// (possibly in another tab or device): check `GET
    /// /api/v1/account/hidden` again.
    HiddenChanged,
    /// The stream fell behind and dropped events: refetch everything.
    Resync,
}

impl Event {
    fn name(&self) -> &'static str {
        match self {
            Event::EntriesAdded { .. } => "entries_added",
            Event::EntriesChanged { .. } => "entries_changed",
            Event::EntriesBulkChanged => "entries_bulk_changed",
            Event::LibraryChanged => "library_changed",
            Event::FeedUpdated { .. } => "feed_updated",
            Event::FeedRefreshed { .. } => "feed_refreshed",
            Event::PreferencesChanged { .. } => "preferences_changed",
            Event::PlaybackChanged { .. } => "playback_changed",
            Event::PlaybackBulkChanged => "playback_bulk_changed",
            Event::HighlightsChanged { .. } => "highlights_changed",
            Event::Notify { .. } => "notify",
            Event::HiddenChanged => "hidden_changed",
            Event::Resync => "resync",
        }
    }
}

/// The broadcast hub. Cheap to clone.
#[derive(Debug, Clone)]
pub struct Events {
    tx: broadcast::Sender<Arc<(i64, Event)>>,
    /// Turns true at shutdown; open streams end so connections can close.
    closed: Arc<watch::Sender<bool>>,
}

impl Default for Events {
    fn default() -> Self {
        Self {
            tx: broadcast::channel(1024).0,
            closed: Arc::new(watch::channel(false).0),
        }
    }
}

impl Events {
    /// Sends an event to one user's streams. Nobody listening is fine.
    pub fn send(&self, user_id: i64, event: Event) {
        let _ = self.tx.send(Arc::new((user_id, event)));
    }

    /// Sends the same event to several users.
    pub fn send_many(&self, user_ids: &[i64], event: &Event) {
        for &user in user_ids {
            self.send(user, event.clone());
        }
    }

    /// Ends every open stream (at shutdown, so graceful shutdown doesn't
    /// wait for clients that never disconnect).
    pub fn close(&self) {
        self.closed.send_replace(true);
    }

    /// A stream of `user_id`'s events. A lagging receiver gets one
    /// [`Event::Resync`] instead of the events it missed. Ends at
    /// [`Events::close`].
    pub fn stream(&self, user_id: i64) -> impl Stream<Item = Event> + Send + use<> {
        let mut closed = self.closed.subscribe();
        let until_closed = async move {
            let _ = closed.wait_for(|c| *c).await;
        };
        BroadcastStream::new(self.tx.subscribe())
            .filter_map(move |item| async move {
                match item {
                    Ok(msg) if msg.0 == user_id => Some(msg.1.clone()),
                    Ok(_) => None,
                    Err(BroadcastStreamRecvError::Lagged(_)) => Some(Event::Resync),
                }
            })
            .take_until(until_closed)
    }
}

/// The signed-in user's live events (Server-Sent Events). Each SSE `event:`
/// name matches the JSON `type`.
#[utoipa::path(get, path = "/api/v1/events", tag = "events",
    responses((status = 200, content_type = "text/event-stream", body = Event,
               description = "A stream of events")))]
pub async fn events(
    State(s): State<AppState>,
    user: CurrentUser,
) -> Sse<impl Stream<Item = Result<SseEvent, Infallible>>> {
    let stream = s.events.stream(user.id).map(|event| {
        Ok(SseEvent::default()
            .event(event.name())
            .json_data(&event)
            .unwrap_or_else(|_| SseEvent::default().event("resync").data("{}")))
    });
    Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(25)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn per_user_delivery() {
        let events = Events::default();
        let mut a = Box::pin(events.stream(1));
        events.send(2, Event::LibraryChanged);
        events.send(1, Event::EntriesChanged { ids: vec![7] });
        assert_eq!(a.next().await, Some(Event::EntriesChanged { ids: vec![7] }));
    }

    #[tokio::test]
    async fn close_ends_streams() {
        let events = Events::default();
        let mut a = Box::pin(events.stream(1));
        events.close();
        assert_eq!(a.next().await, None);
    }

    #[test]
    fn names_match_json_type() {
        let all = [
            Event::EntriesAdded {
                feed_id: 1,
                count: 2,
            },
            Event::EntriesChanged { ids: vec![] },
            Event::EntriesBulkChanged,
            Event::LibraryChanged,
            Event::FeedUpdated { feed_id: 1 },
            Event::PreferencesChanged { version: 3 },
            Event::PlaybackChanged { entry_id: 4 },
            Event::PlaybackBulkChanged,
            Event::HighlightsChanged { entry_id: 5 },
            Event::Notify {
                entry_id: 1,
                feed_id: 2,
                title: None,
                feed_title: String::new(),
            },
            Event::Resync,
        ];
        for e in all {
            let json = serde_json::to_value(&e).unwrap();
            assert_eq!(json["type"], e.name());
        }
    }
}
