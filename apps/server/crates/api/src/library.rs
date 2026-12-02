//! The user's library: folders and subscriptions.

use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use lumen_store::{
    Folder, FolderSettingsPatch, NewSubscription, StoreError, Subscription, SubscriptionPatch,
};
use serde::{Deserialize, Deserializer, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::{
    AppState,
    auth::CurrentUser,
    error::{ApiError, ApiResult, ErrorBody},
    events::Event,
    feeds::feed_address,
    hidden::{ensure_folder_visible, ensure_subscriptions_visible, require_unlocked},
    jobs,
    settings::ServerSettings,
};

/// Folders and subscriptions in one response, for the sidebar.
#[derive(Debug, Serialize, ToSchema)]
pub struct Library {
    pub folders: Vec<Folder>,
    pub subscriptions: Vec<Subscription>,
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct LibraryQuery {
    /// Include hidden feeds and folders (each says `hidden`; a hidden
    /// folder hides everything inside it). Needs hidden feeds unlocked
    /// (403 `hidden_locked` otherwise); without it they are left out.
    #[serde(default)]
    pub include_hidden: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewFolder {
    pub name: String,
    pub parent_id: Option<i64>,
    /// The category of the feeds it will hold (0 to 5). A subfolder has
    /// its parent's (leave it out, or it must match); a top-level folder
    /// without one holds Articles.
    pub category: Option<i16>,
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
    /// A top-level folder's category (0 to 5): its subfolders and every
    /// feed inside change with it. A subfolder has its parent's. Sent with
    /// `parent_id`, the folder moves there and takes the category in one
    /// step (a drag into another category; the parent must be of that
    /// category, or null for its top level).
    pub category: Option<i16>,
    /// Seconds between checks for the feeds inside (60 to 604800).
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<i32>, nullable)]
    pub refresh_interval_secs: Option<Option<i32>>,
    /// Fetch the full article for new entries of the feeds inside.
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<bool>, nullable)]
    pub full_text: Option<Option<bool>>,
    /// Hide the folder, its subfolders and every feed inside (shown again
    /// only while hidden feeds are unlocked).
    pub hidden: Option<bool>,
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
            category: self.category,
            refresh_interval_secs: self.refresh_interval_secs,
            full_text: self.full_text,
            hidden: self.hidden,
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
    /// The category: 0 articles, 1 social, 2 pictures, 3 videos, 4 audio,
    /// 5 notifications. Absent: the folder's, else articles. A folder
    /// holds only feeds of its own category (422 otherwise).
    pub view_type: Option<i16>,
    /// Hide the feed (shown again only while hidden feeds are unlocked).
    #[serde(default)]
    pub hidden: bool,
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
    /// Hide the feed, or show it again (a feed in a hidden folder stays
    /// hidden).
    pub hidden: Option<bool>,
    /// Keep rules' "notify me" silent for this feed (no live notification,
    /// no push).
    pub mute_notifications: Option<bool>,
}

impl SubscriptionPatchBody {
    pub fn to_patch(&self) -> SubscriptionPatch {
        SubscriptionPatch {
            custom_title: self
                .title
                .as_ref()
                .map(|t| t.as_deref().and_then(custom_title)),
            folder_id: self.folder_id,
            view_type: self.view_type,
            sort_order: self.sort_order,
            refresh_interval_secs: self.refresh_interval_secs,
            paused: self.paused,
            full_text: self.full_text,
            hidden: self.hidden,
            mute_notifications: self.mute_notifications,
        }
    }
}

/// Distinguishes a missing field (`None`) from an explicit `null`
/// (`Some(None)`).
fn double_option<'de, T, D>(de: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    Option::<T>::deserialize(de).map(Some)
}

/// A feed's own name as the user typed it: trimmed, at most 300 characters,
/// and blank means none.
pub(crate) fn custom_title(raw: &str) -> Option<String> {
    let title: String = raw.trim().chars().take(300).collect();
    (!title.is_empty()).then_some(title)
}

/// The category of a new subscription: the one asked for, else its folder's
/// (the top level is Articles). Also checks the folder is visible.
pub(crate) async fn new_subscription_view(
    s: &AppState,
    me: &CurrentUser,
    folder_id: Option<i64>,
    view_type: Option<i16>,
) -> ApiResult<i16> {
    ensure_folder_visible(s, me, folder_id).await?;
    let view_type = match view_type {
        Some(view) => view,
        None => s
            .store
            .folder_category(me.id, folder_id)
            .await?
            .unwrap_or(0),
    };
    check_view(view_type)?;
    Ok(view_type)
}

pub(crate) fn check_view(view: i16) -> ApiResult<()> {
    if lumen_store::CATEGORIES.contains(&view) {
        Ok(())
    } else {
        Err(ApiError::invalid("the category (view_type) must be 0 to 5"))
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
    let with_scheme = lumen_core::discover::assume_https(raw);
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
        return Err(feed_limit_error(cap));
    }
    Ok(())
}

/// 403 `feed_limit`: the account has the most subscriptions it may have.
pub fn feed_limit_error(cap: u32) -> ApiError {
    ApiError::new(
        StatusCode::FORBIDDEN,
        "feed_limit",
        format!("this server allows at most {cap} subscriptions per account"),
    )
}

/// Your folders and subscriptions, with unread counts.
///
/// Hidden feeds and folders are left out unless `include_hidden` is set on
/// a session that unlocked them.
#[utoipa::path(get, path = "/api/v1/library", tag = "library", params(LibraryQuery),
    responses((status = 200, body = Library), (status = 403, body = ErrorBody)))]
pub async fn library(
    State(s): State<AppState>,
    me: CurrentUser,
    Query(q): Query<LibraryQuery>,
) -> ApiResult<Json<Library>> {
    if q.include_hidden {
        require_unlocked(&me)?;
    }
    Ok(Json(load_library(&s, me.id, q.include_hidden).await?))
}

/// The user's folders and subscriptions; hidden ones only with
/// `include_hidden`.
pub(crate) async fn load_library(
    s: &AppState,
    user_id: i64,
    include_hidden: bool,
) -> ApiResult<Library> {
    let mut folders = s.store.folders(user_id).await?;
    let mut subscriptions = s.store.subscriptions(user_id).await?;
    if !include_hidden {
        let hidden_folders = s.store.hidden_folder_ids(user_id).await?;
        let hidden_subs = s.store.hidden_subscription_ids(user_id).await?;
        folders.retain(|f| !hidden_folders.contains(&f.id));
        subscriptions.retain(|x| !hidden_subs.contains(&x.id));
    }
    Ok(Library {
        folders,
        subscriptions,
    })
}

#[utoipa::path(post, path = "/api/v1/folders", tag = "library", request_body = NewFolder,
    responses((status = 201, body = Folder), (status = 422, body = ErrorBody)))]
pub async fn create_folder(
    State(s): State<AppState>,
    me: CurrentUser,
    Json(body): Json<NewFolder>,
) -> ApiResult<(StatusCode, Json<Folder>)> {
    ensure_folder_visible(&s, &me, body.parent_id).await?;
    let folder = s
        .store
        .create_folder(me.id, body.parent_id, &body.name, body.category)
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
    ensure_folder_visible(&s, &me, Some(id)).await?;
    ensure_folder_visible(&s, &me, body.parent_id.flatten()).await?;
    // A move and a category together: into another category (ADR 0021).
    let to_category = body.parent_id.zip(body.category);
    let mut settings = body.settings();
    if to_category.is_some() {
        settings.category = None;
    }
    if !settings.is_empty() {
        s.store.update_folder_settings(me.id, id, &settings).await?;
    }
    if let Some((parent, category)) = to_category {
        s.store
            .move_folder_to_category(me.id, id, parent, category, body.sort_order)
            .await?;
    }
    let folder = s
        .store
        .update_folder(
            me.id,
            id,
            body.name.as_deref(),
            if to_category.is_some() {
                None
            } else {
                body.parent_id
            },
            if to_category.is_some() {
                None
            } else {
                body.sort_order
            },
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
/// Subscriptions inside move to the top level (hidden ones stay hidden),
/// or are unsubscribed with `?unsubscribe=true`. Undo with `POST /api/v1/folders/restore` (and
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
    ensure_folder_visible(&s, &me, Some(id)).await?;
    if q.unsubscribe {
        s.store
            .delete_folder_and_feeds(me.id, id, me.hidden_unlocked)
            .await?;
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
    let view_type = new_subscription_view(&s, &me, body.folder_id, body.view_type).await?;
    let url = feed_address(&s, &body.url)?;
    check_feed_cap(&s, me.id, 1).await?;
    let feed = s.store.upsert_feed(&url).await?;
    let subscription = follow_feed(
        &s,
        me.id,
        &feed,
        &NewSubscription {
            folder_id: body.folder_id,
            custom_title: body.title.as_deref().and_then(custom_title),
            view_type,
        },
        body.hidden,
    )
    .await?;
    Ok((StatusCode::CREATED, Json(subscription)))
}

/// Subscribes the user to a stored feed (hidden with `hidden`): "already
/// subscribed" is a 409, a feed nobody fetched yet is queued for its first
/// fetch, and the user's other devices hear about it.
pub(crate) async fn follow_feed(
    s: &AppState,
    user_id: i64,
    feed: &lumen_store::Feed,
    new: &NewSubscription,
    hidden: bool,
) -> ApiResult<Subscription> {
    // One statement, so a locked session never sees a feed followed as hidden.
    // A hidden feed still answers 409 while locked (ADR 0018): refusing it
    // any other way would let a duplicate in or claim a subscription the
    // library then doesn't show. Only the feed preview, which changes
    // nothing, says it isn't followed.
    let subscription = s
        .store
        .subscribe_hidden(user_id, feed.id, new, hidden)
        .await
        .map_err(|e| match e {
            StoreError::Conflict(_) => ApiError::new(
                StatusCode::CONFLICT,
                "already_subscribed",
                "you already follow this feed",
            ),
            other => other.into(),
        })?;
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
    ensure_subscriptions_visible(&s, &me, &[id]).await?;
    ensure_folder_visible(&s, &me, body.folder_id.flatten()).await?;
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
    ensure_subscriptions_visible(&s, &me, &[id]).await?;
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
    ensure_subscriptions_visible(&s, &me, &[id]).await?;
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
    fn custom_titles() {
        assert_eq!(custom_title("  My feed "), Some("My feed".into()));
        assert_eq!(custom_title("   "), None);
        assert_eq!(custom_title(&"é".repeat(400)).unwrap().chars().count(), 300);
    }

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
