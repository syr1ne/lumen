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
use lumen_store::Store;
use serde::Serialize;
use tokio::sync::{broadcast, watch};
use tokio_stream::wrappers::{BroadcastStream, errors::BroadcastStreamRecvError};
use utoipa::ToSchema;

use crate::{
    AppState,
    auth::CurrentUser,
    error::{ApiResult, ErrorBody},
};

/// Something changed for a user. Clients refetch what the event names;
/// events carry ids, not data.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    /// A refresh stored new entries in a feed the user follows.
    EntriesAdded {
        feed_id: i64,
        count: usize,
        /// The number they were stored with: a list whose first page's
        /// `stored_up_to` is lower doesn't show them yet.
        stored_seq: i64,
    },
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

/// How often an open stream checks that its session still exists. Signing
/// out, revoking the session or token, a password change and disabling the
/// account end the session's streams within this long; without the check a
/// stream opened before would go on receiving events.
pub const SESSION_CHECK: Duration = Duration::from_secs(60);

/// Resolves once the session is gone (signed out, revoked, expired, or the
/// account disabled or deleted), checking every `every`. A failed check
/// keeps the stream: the database being away isn't a sign-out.
pub async fn session_ended(store: Store, user_id: i64, session_id: i64, every: Duration) {
    let mut tick = tokio::time::interval(every);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    // The first tick is immediate; the session was just checked.
    tick.tick().await;
    loop {
        tick.tick().await;
        match store.sessions(user_id).await {
            Ok(sessions) if !sessions.iter().any(|x| x.id == session_id) => return,
            Ok(_) => {}
            Err(e) => tracing::debug!(error = %e, "checking an event stream's session failed"),
        }
    }
}

/// The signed-in user's live events (Server-Sent Events). Each SSE `event:`
/// name matches the JSON `type`. An account has at most 16 open at once
/// (every tab and device holds one); more are refused until one closes.
#[utoipa::path(get, path = "/api/v1/events", tag = "events",
    responses((status = 200, content_type = "text/event-stream", body = Event,
               description = "A stream of events"),
              (status = 429, body = ErrorBody,
               description = "The account has as many streams open as it may; `Retry-After` says when to try again")))]
pub async fn events(
    State(s): State<AppState>,
    user: CurrentUser,
) -> ApiResult<Sse<impl Stream<Item = Result<SseEvent, Infallible>>>> {
    // Held while the stream is open.
    let slot = s.limits.begin_event_stream(user.id)?;
    // The stream ends when its session does.
    let ended = session_ended(s.store.clone(), user.id, user.session_id, SESSION_CHECK);
    let stream = s
        .events
        .stream(user.id)
        .take_until(ended)
        .map(move |event| {
            let _open = &slot;
            Ok(SseEvent::default()
                .event(event.name())
                .json_data(&event)
                .unwrap_or_else(|_| SseEvent::default().event("resync").data("{}")))
        });
    Ok(Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(25))))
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

    #[sqlx::test(migrator = "lumen_store::MIGRATOR")]
    async fn streams_end_with_their_session(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let user = store
            .create_user(lumen_store::NewUser {
                username: "myself".into(),
                name: String::new(),
                password_hash: "x".into(),
                invite_code_hash: None,
                first_only: false,
            })
            .await
            .unwrap();
        let (_, hash) = crate::auth::new_token();
        let session = store
            .create_session(
                user.id,
                &hash,
                lumen_store::SessionKind::Device,
                "d",
                None,
                None,
            )
            .await
            .unwrap();
        let events = Events::default();
        let every = Duration::from_millis(20);
        let mut stream = Box::pin(events.stream(user.id).take_until(session_ended(
            store.clone(),
            user.id,
            session.id,
            every,
        )));
        events.send(user.id, Event::LibraryChanged);
        assert_eq!(stream.next().await, Some(Event::LibraryChanged));
        // Still signed in: the stream stays open across several checks.
        let open = tokio::time::timeout(Duration::from_millis(150), stream.next()).await;
        assert!(open.is_err(), "the stream ended early: {open:?}");
        // Revoked: it ends at the next check.
        store.delete_session(user.id, session.id).await.unwrap();
        let ended = tokio::time::timeout(Duration::from_secs(5), stream.next()).await;
        assert_eq!(ended, Ok(None));
    }

    #[test]
    fn names_match_json_type() {
        let all = [
            Event::EntriesAdded {
                feed_id: 1,
                count: 2,
                stored_seq: 3,
            },
            Event::EntriesChanged { ids: vec![] },
            Event::EntriesBulkChanged,
            Event::LibraryChanged,
            Event::FeedUpdated { feed_id: 1 },
            Event::FeedRefreshed {
                feed_id: 1,
                new_entries: Some(2),
                error: None,
            },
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
            Event::HiddenChanged,
            Event::Resync,
        ];
        for e in all {
            let json = serde_json::to_value(&e).unwrap();
            assert_eq!(json["type"], e.name());
        }
    }
}
