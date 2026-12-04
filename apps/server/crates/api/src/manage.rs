//! Managing many subscriptions at once (the feed manager and multi-select):
//! bulk changes, activity stats, refreshing a folder or everything, and
//! putting back what an unsubscribe or a folder delete removed (undo).

use std::collections::{HashMap, HashSet};

use axum::{Json, extract::State, http::StatusCode};
use chrono::{DateTime, Utc};
use lumen_store::{
    FolderSettingsPatch, MAX_BULK, MarkReadBounds, MarkReadScope, RestoredFolder, RestoredParent,
    RestoredSubscription, Subscription, SubscriptionPatch, SubscriptionStats,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{
    AppState,
    auth::CurrentUser,
    discovery::restorable_address,
    error::{ApiError, ApiResult, ErrorBody},
    events::Event,
    hidden::{ensure_folder_ref_visible, ensure_folder_visible, ensure_subscriptions_visible},
    jobs,
    library::{check_feed_cap, check_view, custom_title},
};

/// What to do to every subscription named.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum BulkAction {
    /// Move to a folder, or to the top level with `folder_id: null`. The
    /// folder must hold the feeds' category (422 otherwise).
    Move { folder_id: Option<i64> },
    /// Change the category (0 to 5). Feeds in a folder of another category
    /// move to the top level.
    SetView { view_type: i16 },
    /// Seconds between checks (60 to 604800); `null`: the folder's, else
    /// automatic.
    SetInterval { refresh_interval_secs: Option<i32> },
    /// Pause or resume fetching.
    SetPaused { paused: bool },
    /// Fetch full text for new entries; `null` follows the folder.
    SetFullText { full_text: Option<bool> },
    /// Hide, or show again (feeds in a hidden folder stay hidden).
    SetHidden { hidden: bool },
    /// Mark the feeds' entries read, up to `until` (default now).
    MarkRead { until: Option<DateTime<Utc>> },
    /// Fetch now (paused feeds, feeds checked in the last minute and failing
    /// feeds that are backing off are skipped).
    Refresh,
    /// Unsubscribe. Undo with `POST /api/v1/subscriptions/restore`.
    Unsubscribe,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct BulkChange {
    /// Your subscription ids, at most 1000. One that isn't yours fails the
    /// whole request (404) and nothing changes.
    pub ids: Vec<i64>,
    pub action: BulkAction,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BulkResult {
    /// Subscriptions changed; for `refresh`, feeds queued; for `mark_read`,
    /// entries marked.
    pub count: u64,
}

/// A subscription as it was, to subscribe again with all its settings.
#[derive(Debug, Deserialize, ToSchema)]
pub struct SubscriptionSnapshot {
    /// The feed address (`url` of the subscription).
    pub url: String,
    /// The folder; an unknown one puts it at the top level.
    pub folder_id: Option<i64>,
    /// The custom title (`custom_title`), if any.
    pub title: Option<String>,
    pub view_type: i16,
    pub sort_order: Option<f64>,
    pub refresh_interval_secs: Option<i32>,
    #[serde(default)]
    pub paused: bool,
    pub full_text: Option<bool>,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub mute_notifications: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct RestoreSubscriptions {
    /// At most 1000.
    pub subscriptions: Vec<SubscriptionSnapshot>,
}

/// A deleted folder as it was. `id` and `parent_id` are the old ids: a
/// `parent_id` that names another folder in the same request is mapped to
/// its new id; otherwise it must be one of your folders (or it goes to the
/// top level).
#[derive(Debug, Deserialize, ToSchema)]
pub struct FolderSnapshot {
    pub id: i64,
    pub parent_id: Option<i64>,
    pub name: String,
    pub sort_order: Option<f64>,
    pub icon: Option<String>,
    pub color: Option<String>,
    /// The category (a subfolder restored inside an existing folder takes
    /// that folder's).
    #[serde(default)]
    pub category: i16,
    pub refresh_interval_secs: Option<i32>,
    pub full_text: Option<bool>,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub entry_order: Option<String>,
    #[serde(default)]
    pub pictures_layout: Option<String>,
}

/// Puts a subscription back into a restored folder.
#[derive(Debug, Deserialize, ToSchema)]
pub struct SubscriptionPlacement {
    pub subscription_id: i64,
    /// The folder's old id (from the snapshot).
    pub folder_id: i64,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct RestoreFolders {
    /// At most 2000.
    pub folders: Vec<FolderSnapshot>,
    /// Subscriptions to move back in (ones that are gone are skipped).
    #[serde(default)]
    pub subscriptions: Vec<SubscriptionPlacement>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct IdChange {
    pub old_id: i64,
    pub new_id: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RestoredFolders {
    /// The new id of every folder restored.
    pub folders: Vec<IdChange>,
}

#[derive(Debug, Default, Deserialize, ToSchema)]
pub struct RefreshRequest {
    /// Only the feeds in this folder and its subfolders; absent: all.
    pub folder_id: Option<i64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RefreshQueued {
    /// Feeds queued for a fetch.
    pub queued: usize,
}

/// Most folders one restore may recreate (an account's folder cap).
const MAX_RESTORE_FOLDERS: usize = lumen_store::folders::MAX_FOLDERS as usize;
/// Most subscriptions moved back in one folder restore.
const MAX_PLACEMENTS: usize = 10 * MAX_BULK;

/// Change many subscriptions at once.
///
/// One action for every id, all or nothing. Moving, changing the category,
/// interval, pause, full text and hiding answer with how many subscriptions
/// changed; `refresh` with how many feeds were queued; `mark_read` with how
/// many entries were marked. While hidden feeds are locked, a hidden
/// subscription's id is a 404 like any unknown one.
#[utoipa::path(post, path = "/api/v1/subscriptions/bulk", tag = "library",
    request_body = BulkChange,
    responses(
        (status = 200, body = BulkResult),
        (status = 404, body = ErrorBody, description = "An id isn't one of your subscriptions"),
        (status = 422, body = ErrorBody)))]
pub async fn bulk(
    State(s): State<AppState>,
    me: CurrentUser,
    Json(body): Json<BulkChange>,
) -> ApiResult<Json<BulkResult>> {
    if body.ids.len() > MAX_BULK {
        return Err(ApiError::invalid(format!(
            "at most {MAX_BULK} subscriptions at once"
        )));
    }
    ensure_subscriptions_visible(&s, &me, &body.ids).await?;
    let count = match body.action {
        BulkAction::Move { folder_id } => {
            ensure_folder_ref_visible(&s, &me, folder_id).await?;
            update(
                &s,
                &me,
                &body.ids,
                SubscriptionPatch {
                    folder_id: Some(folder_id),
                    ..Default::default()
                },
            )
            .await?
        }
        BulkAction::SetView { view_type } => {
            check_view(view_type)?;
            update(
                &s,
                &me,
                &body.ids,
                SubscriptionPatch {
                    view_type: Some(view_type),
                    ..Default::default()
                },
            )
            .await?
        }
        BulkAction::SetInterval {
            refresh_interval_secs,
        } => {
            update(
                &s,
                &me,
                &body.ids,
                SubscriptionPatch {
                    refresh_interval_secs: Some(refresh_interval_secs),
                    ..Default::default()
                },
            )
            .await?
        }
        BulkAction::SetPaused { paused } => {
            update(
                &s,
                &me,
                &body.ids,
                SubscriptionPatch {
                    paused: Some(paused),
                    ..Default::default()
                },
            )
            .await?
        }
        BulkAction::SetFullText { full_text } => {
            update(
                &s,
                &me,
                &body.ids,
                SubscriptionPatch {
                    full_text: Some(full_text),
                    ..Default::default()
                },
            )
            .await?
        }
        BulkAction::SetHidden { hidden } => {
            update(
                &s,
                &me,
                &body.ids,
                SubscriptionPatch {
                    hidden: Some(hidden),
                    ..Default::default()
                },
            )
            .await?
        }
        BulkAction::MarkRead { until } => {
            // Every feed in one statement (all or nothing: 404 above for an
            // id that isn't yours).
            let feeds = s.store.subscription_feed_ids(me.id, &body.ids).await?;
            let bounds = MarkReadBounds {
                until,
                ..Default::default()
            };
            let marked = s
                .store
                .mark_read(
                    me.id,
                    MarkReadScope::Feeds(feeds),
                    bounds,
                    me.hidden_listing(),
                )
                .await?
                .len() as u64;
            if marked > 0 {
                s.events.send(me.id, Event::EntriesBulkChanged);
            }
            marked
        }
        BulkAction::Refresh => {
            let feeds = s.store.subscription_feed_ids(me.id, &body.ids).await?;
            let due = s
                .store
                .refreshable_feeds(me.id, None, Some(&feeds), me.hidden_unlocked)
                .await?;
            queue(&s, &due).await?
        }
        BulkAction::Unsubscribe => {
            let gone = s.store.unsubscribe_many(me.id, &body.ids).await?;
            s.events.send(me.id, Event::LibraryChanged);
            s.events.send(me.id, Event::EntriesBulkChanged);
            gone.len() as u64
        }
    };
    Ok(Json(BulkResult { count }))
}

async fn update(
    s: &AppState,
    me: &CurrentUser,
    ids: &[i64],
    patch: SubscriptionPatch,
) -> ApiResult<u64> {
    let n = s.store.update_subscriptions(me.id, ids, &patch).await?;
    s.events.send(me.id, Event::LibraryChanged);
    Ok(n)
}

/// Queues a refresh of each feed and wakes the worker; returns how many
/// (also those already queued).
async fn queue(s: &AppState, feeds: &[i64]) -> ApiResult<u64> {
    jobs::enqueue_refresh_jobs(&s.store, feeds).await?;
    if !feeds.is_empty() {
        s.job_wakeup.notify_one();
    }
    Ok(feeds.len() as u64)
}

/// How active each of your feeds is (for the feed manager).
///
/// Entries in the last 30 days and the newest entry's time, per
/// subscription (hidden ones only while unlocked).
#[utoipa::path(get, path = "/api/v1/subscriptions/stats", tag = "library",
    responses((status = 200, body = Vec<SubscriptionStats>)))]
pub async fn stats(
    State(s): State<AppState>,
    me: CurrentUser,
) -> ApiResult<Json<Vec<SubscriptionStats>>> {
    let mut stats = s.store.subscription_stats(me.id).await?;
    if !me.hidden_unlocked {
        let hidden = s.store.hidden_subscription_ids(me.id).await?;
        stats.retain(|x| !hidden.contains(&x.subscription_id));
    }
    Ok(Json(stats))
}

/// Fetch the feeds of a folder, or all of your feeds, now.
///
/// Paused feeds, feeds checked in the last minute and failing feeds that
/// are backing off are skipped. Entries arrive as live events.
#[utoipa::path(post, path = "/api/v1/refresh", tag = "library",
    request_body = RefreshRequest,
    responses((status = 202, body = RefreshQueued), (status = 404, body = ErrorBody)))]
pub async fn refresh(
    State(s): State<AppState>,
    me: CurrentUser,
    Json(body): Json<RefreshRequest>,
) -> ApiResult<(StatusCode, Json<RefreshQueued>)> {
    ensure_folder_visible(&s, &me, body.folder_id).await?;
    let feeds = s
        .store
        .refreshable_feeds(me.id, body.folder_id, None, me.hidden_unlocked)
        .await?;
    let queued = queue(&s, &feeds).await?;
    Ok((
        StatusCode::ACCEPTED,
        Json(RefreshQueued {
            queued: usize::try_from(queued).unwrap_or(usize::MAX),
        }),
    ))
}

/// Subscribe again to feeds you just unsubscribed from (undo).
///
/// Each comes back with its title, folder, view, position and settings.
/// Ones you already follow are skipped. Read and starred state was never
/// removed, so it comes back too.
#[utoipa::path(post, path = "/api/v1/subscriptions/restore", tag = "library",
    request_body = RestoreSubscriptions,
    responses(
        (status = 201, body = Vec<Subscription>),
        (status = 403, body = ErrorBody, description = "The account reached the server's feed limit"),
        (status = 422, body = ErrorBody)))]
pub async fn restore_subscriptions(
    State(s): State<AppState>,
    me: CurrentUser,
    Json(body): Json<RestoreSubscriptions>,
) -> ApiResult<(StatusCode, Json<Vec<Subscription>>)> {
    if body.subscriptions.len() > MAX_BULK {
        return Err(ApiError::invalid(format!(
            "at most {MAX_BULK} subscriptions at once"
        )));
    }
    // Check everything before changing anything.
    let mut urls = Vec::with_capacity(body.subscriptions.len());
    for snap in &body.subscriptions {
        check_view(snap.view_type)?;
        if snap
            .refresh_interval_secs
            .is_some_and(|secs| !lumen_store::REFRESH_INTERVAL_SECS.contains(&secs))
        {
            return Err(ApiError::invalid(
                "the refresh interval must be 1 minute to 7 days",
            ));
        }
        urls.push(restorable_address(&s, &snap.url).await?);
    }
    check_feed_cap(&s, me.id, body.subscriptions.len() as i64).await?;
    let hidden_folders = if me.hidden_unlocked {
        Default::default()
    } else {
        s.store.hidden_folder_ids(me.id).await?
    };
    let restore: Vec<RestoredSubscription> = body
        .subscriptions
        .iter()
        .zip(urls)
        .map(|(snap, url)| RestoredSubscription {
            url,
            // A folder hidden from this session: the top level (as is one
            // that is gone or of another category, which the store checks).
            folder_id: snap.folder_id.filter(|f| !hidden_folders.contains(f)),
            custom_title: snap.title.as_deref().and_then(custom_title),
            view_type: snap.view_type,
            sort_order: snap.sort_order,
            refresh_interval_secs: snap.refresh_interval_secs,
            paused: snap.paused,
            full_text: snap.full_text,
            hidden: snap.hidden,
            mute_notifications: snap.mute_notifications,
        })
        .collect();
    let (restored, unfetched) = s.store.restore_subscriptions(me.id, &restore).await?;
    queue(&s, &unfetched).await?;
    s.events.send(me.id, Event::LibraryChanged);
    s.events.send(me.id, Event::EntriesBulkChanged);
    Ok((StatusCode::CREATED, Json(restored)))
}

/// Recreate folders you just deleted (undo), with their settings.
///
/// Parents are recreated before their children; subscriptions listed in
/// `subscriptions` move back into the new folders. Answers with each
/// folder's new id.
#[utoipa::path(post, path = "/api/v1/folders/restore", tag = "library",
    request_body = RestoreFolders,
    responses((status = 201, body = RestoredFolders), (status = 422, body = ErrorBody)))]
pub async fn restore_folders(
    State(s): State<AppState>,
    me: CurrentUser,
    Json(body): Json<RestoreFolders>,
) -> ApiResult<(StatusCode, Json<RestoredFolders>)> {
    if body.folders.len() > MAX_RESTORE_FOLDERS || body.subscriptions.len() > MAX_PLACEMENTS {
        return Err(ApiError::invalid("too many folders or subscriptions"));
    }
    let order = parents_first(&body.folders)?;
    // An existing folder outside the snapshot is a parent only if it is
    // yours and this session sees it; otherwise the top level.
    let yours: HashSet<i64> = s
        .store
        .folders(me.id)
        .await?
        .into_iter()
        .map(|f| f.id)
        .collect();
    let (hidden_folders, hidden_subs) = if me.hidden_unlocked {
        Default::default()
    } else {
        (
            s.store.hidden_folder_ids(me.id).await?,
            s.store.hidden_subscription_ids(me.id).await?,
        )
    };
    // Old id -> index in `restore` (parents first).
    let mut index: HashMap<i64, usize> = HashMap::new();
    let mut restore = Vec::with_capacity(order.len());
    for i in order {
        let snap = &body.folders[i];
        let parent = match snap.parent_id {
            None => RestoredParent::Top,
            Some(old) => match index.get(&old) {
                Some(&p) => RestoredParent::Restored(p),
                None if yours.contains(&old) && !hidden_folders.contains(&old) => {
                    RestoredParent::Existing(old)
                }
                None => RestoredParent::Top,
            },
        };
        index.insert(snap.id, restore.len());
        restore.push(RestoredFolder {
            parent,
            name: snap.name.clone(),
            sort_order: snap.sort_order,
            category: snap.category,
            settings: FolderSettingsPatch {
                icon: Some(snap.icon.clone()),
                color: Some(snap.color.clone()),
                category: None,
                refresh_interval_secs: Some(snap.refresh_interval_secs),
                full_text: Some(snap.full_text),
                hidden: Some(snap.hidden),
                entry_order: Some(snap.entry_order.clone()),
                pictures_layout: Some(snap.pictures_layout.clone()),
            },
        });
    }
    // Subscriptions to move back in. While locked, a hidden one is skipped
    // like one that is gone: moving it into a visible folder would show it.
    // The store skips ones that aren't yours or are of another category (a
    // feed whose category changed since stays where it is).
    let placements: Vec<(i64, usize)> = body
        .subscriptions
        .iter()
        .filter(|p| !hidden_subs.contains(&p.subscription_id))
        .filter_map(|p| Some((p.subscription_id, *index.get(&p.folder_id)?)))
        .collect();
    let new_ids = s
        .store
        .restore_folders(me.id, &restore, &placements)
        .await?;
    s.events.send(me.id, Event::LibraryChanged);
    Ok((
        StatusCode::CREATED,
        Json(RestoredFolders {
            folders: body
                .folders
                .iter()
                .map(|f| IdChange {
                    old_id: f.id,
                    new_id: new_ids[index[&f.id]],
                })
                .collect(),
        }),
    ))
}

/// Indexes of `folders` with every parent before its children. Fails on
/// duplicate ids or a cycle.
fn parents_first(folders: &[FolderSnapshot]) -> ApiResult<Vec<usize>> {
    let index: HashMap<i64, usize> = folders.iter().enumerate().map(|(i, f)| (f.id, i)).collect();
    if index.len() != folders.len() {
        return Err(ApiError::invalid("folder ids must be unique"));
    }
    let mut out = Vec::with_capacity(folders.len());
    // 0 = not visited, 1 = in progress, 2 = done.
    let mut state = vec![0u8; folders.len()];
    for start in 0..folders.len() {
        // Walk up to the first ancestor that is done or outside the
        // snapshot, then emit back down.
        let mut chain = Vec::new();
        let mut at = Some(start);
        while let Some(i) = at {
            match state[i] {
                2 => break,
                1 => return Err(ApiError::invalid("the folders form a cycle")),
                _ => {}
            }
            state[i] = 1;
            chain.push(i);
            at = folders[i].parent_id.and_then(|p| index.get(&p).copied());
        }
        for &i in chain.iter().rev() {
            state[i] = 2;
            out.push(i);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(id: i64, parent_id: Option<i64>) -> FolderSnapshot {
        FolderSnapshot {
            id,
            parent_id,
            name: format!("F{id}"),
            sort_order: None,
            icon: None,
            color: None,
            category: 0,
            refresh_interval_secs: None,
            full_text: None,
            hidden: false,
            entry_order: None,
            pictures_layout: None,
        }
    }

    #[test]
    fn parents_come_first() {
        let folders = vec![
            snap(3, Some(2)),
            snap(2, Some(1)),
            snap(1, None),
            snap(4, Some(99)),
        ];
        let order = parents_first(&folders).unwrap();
        let ids: Vec<i64> = order.iter().map(|&i| folders[i].id).collect();
        let pos = |id| ids.iter().position(|&x| x == id).unwrap();
        assert!(pos(1) < pos(2) && pos(2) < pos(3));
        assert_eq!(ids.len(), 4);
        assert!(parents_first(&[snap(1, Some(2)), snap(2, Some(1))]).is_err());
        assert!(parents_first(&[snap(1, None), snap(1, None)]).is_err());
    }

    #[test]
    fn bulk_actions_parse() {
        let b: BulkChange =
            serde_json::from_str(r#"{"ids":[1,2],"action":{"op":"move","folder_id":null}}"#)
                .unwrap();
        assert!(matches!(b.action, BulkAction::Move { folder_id: None }));
        let b: BulkChange = serde_json::from_str(
            r#"{"ids":[1],"action":{"op":"set_interval","refresh_interval_secs":900}}"#,
        )
        .unwrap();
        assert!(matches!(
            b.action,
            BulkAction::SetInterval {
                refresh_interval_secs: Some(900)
            }
        ));
        assert!(
            serde_json::from_str::<BulkChange>(r#"{"ids":[1],"action":{"op":"explode"}}"#).is_err()
        );
    }
}
