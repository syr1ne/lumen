//! The user's library: folders and subscriptions.

use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use std::collections::HashMap;

use lumen_store::{
    Folder, FolderSettingsPatch, List, NewSubscription, StoreError, Subscription, SubscriptionPatch,
};
use serde::{Deserialize, Deserializer, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::{
    AppState,
    auth::CurrentUser,
    error::{ApiError, ApiResult, ErrorBody},
    events::Event,
    feeds::feed_address,
    jobs,
    settings::ServerSettings,
};

/// Folders, subscriptions and lists in one response, for the sidebar.
#[derive(Debug, Serialize, ToSchema)]
pub struct Library {
    pub folders: Vec<Folder>,
    pub subscriptions: Vec<Subscription>,
    pub lists: Vec<LibraryList>,
}

/// A list with its unread count.
#[derive(Debug, Serialize, ToSchema)]
pub struct LibraryList {
    #[serde(flatten)]
    pub list: List,
    /// Unread entries in the list's feeds that you follow (what its timeline
    /// shows); the sum of those subscriptions' unread counts.
    pub unread_count: i64,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewFolder {
    pub name: String,
    pub parent_id: Option<i64>,
}

/// A partial update. Send `"parent_id": null` to move a folder to the top
/// level; leave the field out to keep it where it is. The same goes for the
/// other nullable fields: `null` clears a setting (the folder then follows
/// its parent), a missing field keeps it.
#[derive(Debug, Default, Deserialize, ToSchema)]
pub struct FolderPatch {
    pub name: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<i64>, nullable)]
    pub parent_id: Option<Option<i64>>,
    pub sort_order: Option<f64>,
    /// A short emoji shown instead of the folder icon (1 to 16 characters).
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<String>, nullable)]
    pub icon: Option<Option<String>>,
    /// red, orange, yellow, green, teal, blue, purple or grey.
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<String>, nullable)]
    pub color: Option<Option<String>>,
    /// The view new subscriptions in this folder get (0 to 5).
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<i16>, nullable)]
    pub default_view: Option<Option<i16>>,
    /// Seconds between checks for the feeds inside (60 to 604800).
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<i32>, nullable)]
    pub refresh_interval_secs: Option<Option<i32>>,
    /// Fetch the full article for new entries of the feeds inside.
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<bool>, nullable)]
    pub full_text: Option<Option<bool>>,
    /// Leave the feeds inside out of the All timelines.
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<bool>, nullable)]
    pub hide_from_all: Option<Option<bool>>,
    /// The order of the entries inside: `newest` or `oldest` (null follows
    /// the parent folder, then the account).
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<String>, nullable)]
    pub entry_order: Option<Option<String>>,
    /// The Pictures layout inside: `masonry` or `grid` (null follows the
    /// parent folder, then the account).
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<String>, nullable)]
    pub pictures_layout: Option<Option<String>>,
}

impl FolderPatch {
    pub fn settings(&self) -> FolderSettingsPatch {
        FolderSettingsPatch {
            icon: self.icon.clone(),
            color: self.color.clone(),
            default_view: self.default_view,
            refresh_interval_secs: self.refresh_interval_secs,
            full_text: self.full_text,
            hide_from_all: self.hide_from_all,
            entry_order: self.entry_order.clone(),
            pictures_layout: self.pictures_layout.clone(),
        }
    }
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct DeleteFolderQuery {
    /// Also unsubscribe from the feeds inside (otherwise they move to the
    /// top level).
    #[serde(default)]
    pub unsubscribe: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewSubscriptionBody {
    /// The feed: an `http(s)://` URL, an `rsshub://route`, or a profile
    /// address on a popular site that maps to its feed. Use
    /// `POST /api/v1/discover` first to find the feed of other web pages.
    pub url: String,
    pub folder_id: Option<i64>,
    pub title: Option<String>,
    /// 0 articles, 1 social, 2 pictures, 3 videos, 4 audio, 5 notifications.
    /// Absent: the folder's default view, else articles.
    pub view_type: Option<i16>,
    /// Leave the feed out of the All timelines (it still shows when you
    /// open it). Absent: follow the folder.
    pub hide_from_all: Option<bool>,
}

/// A partial update. `null` clears `title` (back to the feed's own) or
/// `folder_id` (top level); a missing field is left as it is.
#[derive(Debug, Deserialize, ToSchema)]
pub struct SubscriptionPatchBody {
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<String>, nullable)]
    pub title: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<i64>, nullable)]
    pub folder_id: Option<Option<i64>>,
    pub view_type: Option<i16>,
    pub sort_order: Option<f64>,
    /// Seconds between checks (60 to 604800); `null`: the folder's, else
    /// automatic.
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<i32>, nullable)]
    pub refresh_interval_secs: Option<Option<i32>>,
    /// Stop fetching the feed (while nobody else who follows it is active).
    pub paused: Option<bool>,
    /// Fetch the full article for new entries; `null` follows the folder.
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<bool>, nullable)]
    pub full_text: Option<Option<bool>>,
    /// Leave the feed out of the All timelines; `null` follows the folder.
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<bool>, nullable)]
    pub hide_from_all: Option<Option<bool>>,
    /// Keep rules' "notify me" silent for this feed (no live notification,
    /// no push).
    pub mute_notifications: Option<bool>,
}

impl SubscriptionPatchBody {
    pub fn to_patch(&self) -> SubscriptionPatch {
        SubscriptionPatch {
            custom_title: self
                .title
                .clone()
                .map(|t| t.map(|t| t.trim().chars().take(300).collect())),
            folder_id: self.folder_id,
            view_type: self.view_type,
            sort_order: self.sort_order,
            refresh_interval_secs: self.refresh_interval_secs,
            paused: self.paused,
            full_text: self.full_text,
            hide_from_all: self.hide_from_all,
            mute_notifications: self.mute_notifications,
        }
    }
}

/// Distinguishes a missing field (`None`) from an explicit `null`
/// (`Some(None)`).
pub(crate) fn double_option<'de, T, D>(de: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    Option::<T>::deserialize(de).map(Some)
}

pub(crate) fn check_view(view: i16) -> ApiResult<()> {
    if (0..=5).contains(&view) {
        Ok(())
    } else {
        Err(ApiError::invalid("view_type must be 0 to 5"))
    }
}

/// Checks and normalises a feed URL: `http`, `https` or `rsshub` only, no
/// credentials, at most 2048 bytes. Where the URL may point (private
/// addresses and so on) is checked by the SSRF guard when it is fetched.
pub fn normalize_feed_url(raw: &str) -> ApiResult<String> {
    let raw = raw.trim();
    if raw.len() > 2048 {
        return Err(ApiError::invalid("that URL is too long"));
    }
    let with_scheme = if raw.contains("://") {
        raw.to_owned()
    } else {
        format!("https://{raw}")
    };
    let mut url = url::Url::parse(&with_scheme)
        .map_err(|_| ApiError::invalid("that doesn't look like a URL"))?;
    match url.scheme() {
        "http" | "https" => {
            if url.host_str().is_none_or(str::is_empty) {
                return Err(ApiError::invalid("the URL needs a host"));
            }
        }
        "rsshub" => {}
        _ => {
            return Err(ApiError::invalid(
                "only http, https and rsshub URLs can be followed",
            ));
        }
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(ApiError::invalid(
            "URLs with a user name or password aren't supported",
        ));
    }
    url.set_fragment(None);
    Ok(url.into())
}

/// Fails when adding `adding` subscriptions would pass the server's
/// per-account limit.
pub async fn check_feed_cap(s: &AppState, user_id: i64, adding: i64) -> ApiResult<()> {
    let cap = ServerSettings::load(s).await?.max_feeds_per_user;
    if cap > 0 && s.store.subscription_count(user_id).await? + adding > i64::from(cap) {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "feed_limit",
            format!("this server allows at most {cap} subscriptions per account"),
        ));
    }
    Ok(())
}

#[utoipa::path(get, path = "/api/v1/library", tag = "library",
    responses((status = 200, body = Library)))]
pub async fn library(State(s): State<AppState>, me: CurrentUser) -> ApiResult<Json<Library>> {
    let subscriptions = s.store.subscriptions(me.id).await?;
    // List counts come from the subscription counts already computed, so the
    // lists cost one cheap query however many there are.
    let unread: HashMap<i64, i64> = subscriptions
        .iter()
        .map(|sub| (sub.feed_id, sub.unread_count))
        .collect();
    let lists = s
        .store
        .lists(me.id)
        .await?
        .into_iter()
        .map(|list| LibraryList {
            unread_count: list.feed_ids.iter().filter_map(|id| unread.get(id)).sum(),
            list,
        })
        .collect();
    Ok(Json(Library {
        folders: s.store.folders(me.id).await?,
        subscriptions,
        lists,
    }))
}

#[utoipa::path(post, path = "/api/v1/folders", tag = "library", request_body = NewFolder,
    responses((status = 201, body = Folder), (status = 422, body = ErrorBody)))]
pub async fn create_folder(
    State(s): State<AppState>,
    me: CurrentUser,
    Json(body): Json<NewFolder>,
) -> ApiResult<(StatusCode, Json<Folder>)> {
    let folder = s
        .store
        .create_folder(me.id, body.parent_id, &body.name)
        .await?;
    s.events.send(me.id, Event::LibraryChanged);
    Ok((StatusCode::CREATED, Json(folder)))
}

#[utoipa::path(patch, path = "/api/v1/folders/{id}", tag = "library",
    params(("id" = i64, Path)), request_body = FolderPatch,
    responses((status = 200, body = Folder), (status = 404, body = ErrorBody), (status = 422, body = ErrorBody)))]
pub async fn update_folder(
    State(s): State<AppState>,
    me: CurrentUser,
    Path(id): Path<i64>,
    Json(body): Json<FolderPatch>,
) -> ApiResult<Json<Folder>> {
    let settings = body.settings();
    if !settings.is_empty() {
        s.store.update_folder_settings(me.id, id, &settings).await?;
    }
    let folder = s
        .store
        .update_folder(
            me.id,
            id,
            body.name.as_deref(),
            body.parent_id,
            body.sort_order,
        )
        .await?;
    if body.parent_id.is_some() {
        // Moving changes what the feeds inside inherit.
        s.store.pull_in_checks(me.id).await?;
    }
    s.events.send(me.id, Event::LibraryChanged);
    Ok(Json(folder))
}

/// Delete a folder and its subfolders.
///
/// Subscriptions inside move to the top level, or are unsubscribed with
/// `?unsubscribe=true`. Undo with `POST /api/v1/folders/restore` (and
/// `POST /api/v1/subscriptions/restore` for unsubscribed feeds).
#[utoipa::path(delete, path = "/api/v1/folders/{id}", tag = "library",
    params(("id" = i64, Path), DeleteFolderQuery),
    responses((status = 204), (status = 404, body = ErrorBody)))]
pub async fn delete_folder(
    State(s): State<AppState>,
    me: CurrentUser,
    Path(id): Path<i64>,
    Query(q): Query<DeleteFolderQuery>,
) -> ApiResult<StatusCode> {
    if q.unsubscribe {
        s.store.delete_folder_and_feeds(me.id, id).await?;
        s.events.send(me.id, Event::EntriesBulkChanged);
    } else {
        s.store.delete_folder(me.id, id).await?;
    }
    s.events.send(me.id, Event::LibraryChanged);
    Ok(StatusCode::NO_CONTENT)
}

/// Follow a feed. A feed new to the server is fetched right away in the
/// background; its entries and any fetch error arrive as live events.
#[utoipa::path(post, path = "/api/v1/subscriptions", tag = "library",
    request_body = NewSubscriptionBody,
    responses(
        (status = 201, body = Subscription),
        (status = 403, body = ErrorBody, description = "The account reached the server's feed limit"),
        (status = 409, body = ErrorBody, description = "Already subscribed"),
        (status = 422, body = ErrorBody)))]
pub async fn subscribe(
    State(s): State<AppState>,
    me: CurrentUser,
    Json(body): Json<NewSubscriptionBody>,
) -> ApiResult<(StatusCode, Json<Subscription>)> {
    let view_type = match body.view_type {
        Some(view) => view,
        None => s.store.default_view_in(me.id, body.folder_id).await?,
    };
    check_view(view_type)?;
    let url = feed_address(&s, &body.url)?;
    check_feed_cap(&s, me.id, 1).await?;
    let feed = s.store.upsert_feed(&url).await?;
    let subscription = follow_feed(
        &s,
        me.id,
        &feed,
        &NewSubscription {
            folder_id: body.folder_id,
            custom_title: body.title.map(|t| t.trim().chars().take(300).collect()),
            view_type,
        },
        body.hide_from_all,
    )
    .await?;
    Ok((StatusCode::CREATED, Json(subscription)))
}

/// Subscribes the user to a stored feed: "already subscribed" is a 409, a
/// feed nobody fetched yet is queued for its first fetch, and the user's
/// other devices hear about it.
pub(crate) async fn follow_feed(
    s: &AppState,
    user_id: i64,
    feed: &lumen_store::Feed,
    new: &NewSubscription,
    hide_from_all: Option<bool>,
) -> ApiResult<Subscription> {
    let mut subscription = s
        .store
        .subscribe(user_id, feed.id, new)
        .await
        .map_err(|e| match e {
            StoreError::Conflict(_) => ApiError::new(
                StatusCode::CONFLICT,
                "already_subscribed",
                "you already follow this feed",
            ),
            other => other.into(),
        })?;
    if hide_from_all.is_some() {
        subscription = s
            .store
            .update_subscription(
                user_id,
                subscription.id,
                &SubscriptionPatch {
                    hide_from_all: Some(hide_from_all),
                    ..Default::default()
                },
            )
            .await?;
    }
    if feed.last_checked_at.is_none() {
        jobs::enqueue_refresh(s, feed.id).await?;
    }
    s.events.send(user_id, Event::LibraryChanged);
    Ok(subscription)
}

#[utoipa::path(patch, path = "/api/v1/subscriptions/{id}", tag = "library",
    params(("id" = i64, Path)), request_body = SubscriptionPatchBody,
    responses((status = 200, body = Subscription), (status = 404, body = ErrorBody), (status = 422, body = ErrorBody)))]
pub async fn update_subscription(
    State(s): State<AppState>,
    me: CurrentUser,
    Path(id): Path<i64>,
    Json(body): Json<SubscriptionPatchBody>,
) -> ApiResult<Json<Subscription>> {
    if let Some(view) = body.view_type {
        check_view(view)?;
    }
    let patch = body.to_patch();
    let subscription = s.store.update_subscription(me.id, id, &patch).await?;
    s.events.send(me.id, Event::LibraryChanged);
    Ok(Json(subscription))
}

#[utoipa::path(delete, path = "/api/v1/subscriptions/{id}", tag = "library",
    params(("id" = i64, Path)),
    responses((status = 204), (status = 404, body = ErrorBody)))]
pub async fn unsubscribe(
    State(s): State<AppState>,
    me: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    s.store.unsubscribe(me.id, id).await?;
    s.events.send(me.id, Event::LibraryChanged);
    Ok(StatusCode::NO_CONTENT)
}

/// Options for fetching a subscription now.
#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct RefreshOptions {
    /// Re-fetch ignoring HTTP caches (and a failing feed's back-off), and
    /// send a `feed_refreshed` event with the result. At most once every
    /// 10 seconds per feed (429 otherwise).
    #[serde(default)]
    pub force: bool,
}

/// Fetch a subscription's feed now instead of waiting for its schedule.
///
/// At most once a minute, and not while a failing feed is backing off; the
/// request is accepted either way. A paused subscription can still be
/// refreshed this way. With `force`, the feed is fetched whatever its
/// caches say, and a `feed_refreshed` event reports how it went.
#[utoipa::path(post, path = "/api/v1/subscriptions/{id}/refresh", tag = "library",
    params(("id" = i64, Path), RefreshOptions),
    responses((status = 202), (status = 404, body = ErrorBody), (status = 429, body = ErrorBody)))]
pub async fn refresh_subscription(
    State(s): State<AppState>,
    me: CurrentUser,
    Path(id): Path<i64>,
    Query(options): Query<RefreshOptions>,
) -> ApiResult<StatusCode> {
    let subscription = s.store.subscription(me.id, id).await?;
    let feed = s.store.feed(subscription.feed_id).await?;
    let since_check = feed.last_checked_at.map(|t| chrono::Utc::now() - t);
    if options.force {
        if since_check.is_some_and(|d| d < chrono::Duration::seconds(REFETCH_EVERY_SECS)) {
            return Err(ApiError::too_many("this feed was fetched a moment ago"));
        }
        jobs::enqueue_refetch(&s, subscription.feed_id, me.id).await?;
        return Ok(StatusCode::ACCEPTED);
    }
    // Not more than once a minute, and not while a failing feed backs off
    // (it may have asked us to wait with Retry-After).
    let just_checked = since_check.is_some_and(|d| d < chrono::Duration::seconds(60));
    let backing_off = feed.error_count > 0 && feed.next_check_at > chrono::Utc::now();
    if !just_checked && !backing_off {
        jobs::enqueue_refresh(&s, subscription.feed_id).await?;
    }
    Ok(StatusCode::ACCEPTED)
}

/// The shortest time between two re-fetches of one feed.
const REFETCH_EVERY_SECS: i64 = 10;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feed_urls() {
        assert_eq!(
            normalize_feed_url(" example.com/feed.xml#top ").unwrap(),
            "https://example.com/feed.xml"
        );
        assert_eq!(
            normalize_feed_url("rsshub://github/issue/a/b").unwrap(),
            "rsshub://github/issue/a/b"
        );
        for bad in [
            "file:///etc/passwd",
            "ftp://example.com/x",
            "https://user:pw@example.com/feed",
            "javascript:alert(1)",
            "http://",
        ] {
            assert!(normalize_feed_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn patch_distinguishes_null_from_missing() {
        let p: SubscriptionPatchBody = serde_json::from_str(r#"{"folder_id": null}"#).unwrap();
        assert_eq!(p.folder_id, Some(None));
        assert_eq!(p.title, None);
        let p: SubscriptionPatchBody = serde_json::from_str(r#"{"folder_id": 3}"#).unwrap();
        assert_eq!(p.folder_id, Some(Some(3)));
    }
}
