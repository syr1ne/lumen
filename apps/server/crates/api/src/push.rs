//! Web Push (VAPID, no third-party service): the browsers that turned push
//! on, and sending them rules' "notify me".
//!
//! The server makes its VAPID key pair on first start and keeps it in the
//! database (`vapid_keys`, plain text: see migration 0014), unless the
//! operator sets `VAPID_PRIVATE_KEY`. Only the public key is ever sent.
//!
//! Deliveries go through [`PushClient`]: https endpoints on public
//! addresses only, no redirects, no proxy. A 404 or 410 from the push
//! service means the browser dropped the subscription: the row goes. Other
//! failures are kept on the row for the settings page. Each user gets at
//! most [`MAX_PUSHES`] pushes per [`PUSH_WINDOW`], so a burst of matching
//! entries can't flood a phone.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use lumen_core::webpush::{
    Delivery, EndpointPolicy, PushClient, PushMessage, SubscriptionKeys, Vapid, validate_endpoint,
    validate_keys,
};
use lumen_store::{NewPushSubscription, PushDevice, Store, StoreError};
use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;
use utoipa::ToSchema;

use crate::{
    AppState,
    auth::CurrentUser,
    error::{ApiError, ApiResult, ErrorBody},
};

/// Automatic pushes one user may get in [`PUSH_WINDOW`].
pub const MAX_PUSHES: u32 = 30;
pub const PUSH_WINDOW: Duration = Duration::from_secs(10 * 60);
/// Browsers one account may have push on in.
pub const MAX_DEVICES: usize = 50;
/// Deliveries in flight at once, all users together.
const CONCURRENCY: usize = 8;
/// How long a push service keeps a message for a browser that is offline.
const TTL_SECS: u32 = 24 * 3600;
const MAX_TITLE: usize = 200;
const MAX_BODY: usize = 300;

/// How the server sends pushes (from its configuration).
#[derive(Debug, Clone)]
pub struct PushConfig {
    /// `VAPID_PRIVATE_KEY`: wins over the stored key, never stored.
    pub private_key: Option<String>,
    /// The VAPID `sub` claim: a `mailto:` or `https:` address push services
    /// can reach the operator at (`VAPID_SUBJECT`).
    pub subject: String,
    pub policy: EndpointPolicy,
}

/// What a notification shows. `url` is a path inside Lumen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Notice {
    pub title: String,
    pub body: String,
    pub url: String,
    /// Notifications with the same tag replace each other.
    pub tag: String,
}

impl Notice {
    /// The JSON the service worker reads, with long text cut.
    fn payload(&self) -> Vec<u8> {
        let cut = |s: &str, n: usize| s.chars().take(n).collect::<String>();
        serde_json::json!({
            "title": cut(&self.title, MAX_TITLE),
            "body": cut(&self.body, MAX_BODY),
            "url": cut(&self.url, 300),
            "tag": cut(&self.tag, 64),
        })
        .to_string()
        .into_bytes()
    }
}

/// The push for a live event, when it is one people should see while
/// Lumen is closed (a rule's "notify me"). Opens the entry in its feed.
pub fn push_notice(event: &crate::events::Event) -> Option<Notice> {
    match event {
        crate::events::Event::Notify {
            entry_id,
            feed_id,
            title,
            feed_title,
        } => {
            let title = title.as_deref().map(str::trim).filter(|t| !t.is_empty());
            Some(Notice {
                title: title.unwrap_or(feed_title).to_owned(),
                body: if title.is_some() {
                    feed_title.clone()
                } else {
                    String::new()
                },
                url: format!("/feed/{feed_id}?entry={entry_id}"),
                tag: format!("lumen-entry-{entry_id}"),
            })
        }
        _ => None,
    }
}

/// The outcome of sending to a user's browsers.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct PushReport {
    /// Accepted by the push service.
    pub sent: u32,
    /// Refused or unreachable (the device list shows why).
    pub failed: u32,
    /// Subscriptions the push service no longer knew; removed.
    pub removed: u32,
}

/// Sends pushes. Cheap to clone.
#[derive(Clone)]
pub struct Push(Arc<PushInner>);

struct PushInner {
    store: Store,
    client: PushClient,
    vapid: Vapid,
    subject: String,
    sends: Semaphore,
    /// Per user: pushes in the current window and when it started.
    counts: Mutex<HashMap<i64, (u32, Instant)>>,
}

impl std::fmt::Debug for Push {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Push")
            .field("vapid", &self.0.vapid)
            .finish_non_exhaustive()
    }
}

impl Push {
    /// Loads (or makes and stores) the VAPID key pair.
    pub async fn start(store: Store, config: &PushConfig) -> Result<Self, String> {
        let vapid = match config
            .private_key
            .as_deref()
            .filter(|k| !k.trim().is_empty())
        {
            Some(k) => Vapid::from_private(k)
                .ok_or("VAPID_PRIVATE_KEY isn't a base64url P-256 private key")?,
            None => {
                let stored = match store.vapid_keys().await.map_err(|e| e.to_string())? {
                    Some(pair) => pair,
                    None => {
                        let fresh = Vapid::generate();
                        tracing::info!("made the Web Push (VAPID) key pair");
                        store
                            .init_vapid_keys(&fresh.private_b64(), &fresh.public_b64())
                            .await
                            .map_err(|e| e.to_string())?
                    }
                };
                Vapid::from_private(&stored.0)
                    .ok_or("the stored VAPID key is unreadable (vapid_keys)")?
            }
        };
        Ok(Self(Arc::new(PushInner {
            store,
            client: PushClient::new(config.policy)?,
            vapid,
            subject: config.subject.clone(),
            sends: Semaphore::new(CONCURRENCY),
            counts: Mutex::new(HashMap::new()),
        })))
    }

    /// The key browsers subscribe with (`applicationServerKey`).
    pub fn public_key(&self) -> String {
        self.0.vapid.public_b64()
    }

    pub fn policy(&self) -> EndpointPolicy {
        self.0.client.policy()
    }

    /// Counts one automatic push for `user`; false when over the limit.
    fn take(&self, user: i64) -> bool {
        let mut counts = self.0.counts.lock().expect("not poisoned");
        counts.retain(|_, (_, at)| at.elapsed() < PUSH_WINDOW);
        let entry = counts.entry(user).or_insert((0, Instant::now()));
        if entry.0 >= MAX_PUSHES {
            return false;
        }
        entry.0 += 1;
        true
    }

    /// Sends `notice` to the user's browsers in the background (rate
    /// limited). Returns at once.
    pub fn notify(&self, user: i64, notice: Notice) {
        if !self.take(user) {
            tracing::debug!(user, "push limit reached; notification not pushed");
            return;
        }
        let push = self.clone();
        tokio::spawn(async move {
            if let Err(e) = push.send(user, None, &notice).await {
                tracing::warn!(user, error = %e, "sending pushes failed");
            }
        });
    }

    /// Sends `notice` to the user's browsers (`only`: one of them) and
    /// records each result.
    pub async fn send(
        &self,
        user: i64,
        only: Option<i64>,
        notice: &Notice,
    ) -> Result<PushReport, StoreError> {
        let targets = self.0.store.push_targets(user, only).await?;
        let payload = notice.payload();
        let now = chrono::Utc::now().timestamp();
        let mut report = PushReport::default();
        for t in targets {
            let Ok(endpoint) = url::Url::parse(&t.endpoint) else {
                self.0.store.drop_push_subscription(t.id).await?;
                report.removed += 1;
                continue;
            };
            let keys = SubscriptionKeys {
                p256dh: t.p256dh,
                auth: t.auth,
            };
            let delivery = {
                let _permit = self.0.sends.acquire().await.expect("never closed");
                self.0
                    .client
                    .send(
                        &self.0.vapid,
                        &self.0.subject,
                        now,
                        PushMessage {
                            endpoint: &endpoint,
                            keys: &keys,
                            payload: &payload,
                            ttl_secs: TTL_SECS,
                            topic: None,
                        },
                    )
                    .await
            };
            match delivery {
                Delivery::Sent => {
                    self.0.store.record_push_result(t.id, None).await?;
                    report.sent += 1;
                }
                Delivery::Gone => {
                    tracing::info!(subscription = t.id, "push subscription expired; removed");
                    self.0.store.drop_push_subscription(t.id).await?;
                    report.removed += 1;
                }
                Delivery::Failed(why) => {
                    tracing::info!(subscription = t.id, error = %why, "push not delivered");
                    self.0.store.record_push_result(t.id, Some(&why)).await?;
                    report.failed += 1;
                }
            }
        }
        Ok(report)
    }
}

/// Where the API and the refresh worker find the push sender: set once at
/// startup by [`AppState::start_push`]. Empty (push off) until then.
#[derive(Clone, Default)]
pub struct PushSlot(Arc<OnceLock<Push>>);

impl PushSlot {
    pub fn get(&self) -> Option<&Push> {
        self.0.get()
    }

    /// Sets the sender; a second call is ignored.
    pub fn set(&self, push: Push) {
        let _ = self.0.set(push);
    }

    /// Pushes `notice` to `user`, when push is set up.
    pub fn notify(&self, user: i64, notice: Notice) {
        if let Some(p) = self.get() {
            p.notify(user, notice);
        }
    }
}

impl AppState {
    /// Loads the VAPID key pair and turns push on.
    pub async fn start_push(&self, config: &PushConfig) -> Result<(), String> {
        self.push
            .set(Push::start(self.store.clone(), config).await?);
        Ok(())
    }

    fn pusher(&self) -> ApiResult<&Push> {
        self.push.get().ok_or_else(|| {
            ApiError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "push_unavailable",
                "push notifications aren't set up on this server",
            )
        })
    }
}

/// The server's push key and your browsers that receive pushes.
#[derive(Debug, Serialize, ToSchema)]
pub struct PushInfo {
    /// The VAPID public key (base64url) for `PushManager.subscribe`;
    /// `null` when push isn't set up on this server.
    pub public_key: Option<String>,
    /// Newest first; `current` marks the ones this session made.
    pub devices: Vec<PushDevice>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PushKeys {
    pub p256dh: String,
    pub auth: String,
}

/// `PushSubscription.toJSON()`, plus a name for the device list.
#[derive(Debug, Deserialize, ToSchema)]
pub struct PushSubscribe {
    pub endpoint: String,
    pub keys: PushKeys,
    /// "Chrome on macOS" (at most 100 characters).
    #[serde(default)]
    pub name: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PushUnsubscribe {
    pub endpoint: String,
}

#[derive(Debug, Default, Deserialize, ToSchema)]
pub struct PushTest {
    /// One browser; absent: all of yours.
    pub id: Option<i64>,
}

/// Push key and devices.
///
/// The public key is what browsers subscribe with; the devices are your
/// browsers that receive notifications.
#[utoipa::path(get, path = "/api/v1/push", tag = "push",
    responses((status = 200, body = PushInfo)))]
pub async fn push_info(State(s): State<AppState>, me: CurrentUser) -> ApiResult<Json<PushInfo>> {
    Ok(Json(PushInfo {
        public_key: s.push.get().map(Push::public_key),
        devices: s.store.push_devices(me.id, me.session_id).await?,
    }))
}

/// Turn push on for this browser.
///
/// Stores the browser's subscription for this session (signing out removes
/// it). Subscribing an endpoint again updates it; an endpoint another
/// account used on this browser moves to you. Answers the device.
#[utoipa::path(post, path = "/api/v1/push/subscriptions", tag = "push",
    request_body = PushSubscribe,
    responses((status = 201, body = PushDevice), (status = 422, body = ErrorBody),
        (status = 503, body = ErrorBody)))]
pub async fn push_subscribe(
    State(s): State<AppState>,
    me: CurrentUser,
    Json(body): Json<PushSubscribe>,
) -> ApiResult<(StatusCode, Json<PushDevice>)> {
    let push = s.pusher()?;
    let endpoint = validate_endpoint(body.endpoint.trim(), push.policy())
        .map_err(ApiError::invalid)?
        .to_string();
    let keys = SubscriptionKeys {
        p256dh: body.keys.p256dh.trim().into(),
        auth: body.keys.auth.trim().into(),
    };
    validate_keys(&keys).map_err(ApiError::invalid)?;
    let devices = s.store.push_devices(me.id, me.session_id).await?;
    if devices.len() >= MAX_DEVICES && !devices.iter().any(|d| d.endpoint == endpoint) {
        return Err(ApiError::invalid(format!(
            "push is on in {MAX_DEVICES} browsers already; turn it off in one first"
        )));
    }
    let name: String = body
        .name
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(100)
        .collect();
    let id = s
        .store
        .upsert_push_subscription(
            me.id,
            me.session_id,
            &NewPushSubscription {
                endpoint,
                p256dh: keys.p256dh,
                auth: keys.auth,
                name,
            },
        )
        .await?;
    let device = s
        .store
        .push_devices(me.id, me.session_id)
        .await?
        .into_iter()
        .find(|d| d.id == id)
        .ok_or_else(ApiError::not_found)?;
    Ok((StatusCode::CREATED, Json(device)))
}

/// Turn push off for a browser by its endpoint.
///
/// Used by the browser itself, which knows its endpoint. Answers 204 even
/// when the endpoint wasn't yours or is already gone.
#[utoipa::path(post, path = "/api/v1/push/unsubscribe", tag = "push",
    request_body = PushUnsubscribe,
    responses((status = 204)))]
pub async fn push_unsubscribe(
    State(s): State<AppState>,
    me: CurrentUser,
    Json(body): Json<PushUnsubscribe>,
) -> ApiResult<StatusCode> {
    s.store
        .delete_push_endpoint(me.id, body.endpoint.trim())
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Turn push off for one of your browsers.
#[utoipa::path(delete, path = "/api/v1/push/subscriptions/{id}", tag = "push",
    params(("id" = i64, Path)),
    responses((status = 204), (status = 404, body = ErrorBody)))]
pub async fn delete_push_subscription(
    State(s): State<AppState>,
    me: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    s.store.delete_push_subscription(me.id, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Send a test notification.
///
/// To one of your browsers (`id`) or all of them. Waits for the push
/// services' answers and reports them; expired subscriptions are removed.
#[utoipa::path(post, path = "/api/v1/push/test", tag = "push",
    request_body = PushTest,
    responses((status = 200, body = PushReport), (status = 429, body = ErrorBody),
        (status = 503, body = ErrorBody)))]
pub async fn push_test(
    State(s): State<AppState>,
    me: CurrentUser,
    Json(body): Json<PushTest>,
) -> ApiResult<Json<PushReport>> {
    let push = s.pusher()?;
    s.limits.take_push_test(me.id)?;
    let notice = Notice {
        title: "Lumen".into(),
        body: "Test notification: push works in this browser.".into(),
        url: "/settings/notifications".into(),
        tag: "lumen-test".into(),
    };
    Ok(Json(push.send(me.id, body.id, &notice).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notify_events_become_notices() {
        use crate::events::Event;
        let n = push_notice(&Event::Notify {
            entry_id: 5,
            feed_id: 2,
            title: Some("Hello".into()),
            feed_title: "Blog".into(),
        })
        .unwrap();
        assert_eq!(
            n,
            Notice {
                title: "Hello".into(),
                body: "Blog".into(),
                url: "/feed/2?entry=5".into(),
                tag: "lumen-entry-5".into(),
            }
        );
        let untitled = push_notice(&Event::Notify {
            entry_id: 5,
            feed_id: 2,
            title: Some(" ".into()),
            feed_title: "Blog".into(),
        })
        .unwrap();
        assert_eq!(
            (untitled.title.as_str(), untitled.body.as_str()),
            ("Blog", "")
        );
        assert!(push_notice(&Event::Resync).is_none());
    }

    #[test]
    fn payload_cuts_long_text() {
        let n = Notice {
            title: "t".repeat(1000),
            body: "b".repeat(1000),
            url: "/feed/1?entry=2".into(),
            tag: "lumen-entry-2".into(),
        };
        let v: serde_json::Value = serde_json::from_slice(&n.payload()).unwrap();
        assert_eq!(v["title"].as_str().unwrap().len(), MAX_TITLE);
        assert_eq!(v["body"].as_str().unwrap().len(), MAX_BODY);
        assert_eq!(v["url"], "/feed/1?entry=2");
        // Fits one encrypted push message.
        assert!(n.payload().len() < 3000);
    }
}
