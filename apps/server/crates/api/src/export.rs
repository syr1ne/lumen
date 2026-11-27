//! "Export your data": one JSON download with everything an account holds,
//! so it can be kept or moved elsewhere. Subscriptions also come as OPML
//! (inside the JSON), which other readers import.
//!
//! Whole-server backups are `pg_dump`'s job (see `apps/server/README.md`);
//! this never reads another account's data.

use std::collections::HashMap;

use axum::{
    Json,
    extract::State,
    http::{HeaderValue, header},
    response::{IntoResponse, Response},
};
use chrono::{DateTime, Utc};
use lumen_core::opml::{self, OpmlDoc};
use lumen_store::{Folder, HighlightQuery, List, ListedHighlight, SavedEntry, Subscription};
use serde::Serialize;
use utoipa::ToSchema;

use crate::{
    AppState,
    auth::CurrentUser,
    error::{ApiResult, ErrorBody},
    feeds::{ExportOptions, opml_level},
    preferences::Preferences,
    rules::Rule,
    smart_folders::SmartFolder,
};

/// Most saved entries in one export.
pub const MAX_SAVED_ENTRIES: i64 = 50_000;

#[derive(Debug, Serialize, ToSchema)]
pub struct ExportAccount {
    pub email: String,
    pub name: String,
    pub created_at: DateTime<Utc>,
}

/// A list with its feeds' addresses (feed ids mean nothing elsewhere).
#[derive(Debug, Serialize, ToSchema)]
pub struct ExportList {
    #[serde(flatten)]
    pub list: List,
    pub feed_urls: Vec<String>,
}

/// Everything an account holds.
#[derive(Debug, Serialize, ToSchema)]
pub struct DataExport {
    /// Always `lumen-export`.
    pub format: &'static str,
    /// The layout's version; it changes only when fields are removed or
    /// change meaning.
    pub version: u32,
    pub exported_at: DateTime<Utc>,
    pub account: ExportAccount,
    /// The subscriptions as an OPML document (as `GET /api/v1/opml`).
    pub subscriptions_opml: String,
    pub folders: Vec<Folder>,
    pub subscriptions: Vec<Subscription>,
    /// Starred and read-later entries, most recently saved first.
    pub saved_entries: Vec<SavedEntry>,
    pub rules: Vec<Rule>,
    pub smart_folders: Vec<SmartFolder>,
    pub lists: Vec<ExportList>,
    pub preferences: Preferences,
    /// Highlighted passages with their notes and entries, newest first.
    pub highlights: Vec<ListedHighlight>,
}

/// Download everything in your account as one JSON file.
///
/// Subscriptions (also as OPML), folders, starred and read-later entries,
/// rules, smart folders, lists, preferences and highlights. Limited to a few exports an
/// hour.
#[utoipa::path(get, path = "/api/v1/account/export", tag = "account",
    responses(
        (status = 200, body = DataExport, description = "A JSON attachment"),
        (status = 429, body = ErrorBody)))]
pub async fn export(State(s): State<AppState>, me: CurrentUser) -> ApiResult<Response> {
    s.limits.take_export(me.id)?;
    let user = s.store.user(me.id).await?;
    let folders = s.store.folders(me.id).await?;
    let subscriptions = s.store.subscriptions(me.id).await?;
    let subscriptions_opml = opml::export(&OpmlDoc {
        title: Some("Lumen subscriptions".into()),
        root: opml_level(&s, ExportOptions::default(), None, &folders, &subscriptions),
    });
    let mut urls: HashMap<i64, String> = subscriptions
        .iter()
        .map(|sub| (sub.feed_id, sub.url.clone()))
        .collect();
    let mut lists = Vec::new();
    for list in s.store.lists(me.id).await? {
        let mut feed_urls = Vec::with_capacity(list.feed_ids.len());
        for id in &list.feed_ids {
            if !urls.contains_key(id) {
                match s.store.feed(*id).await {
                    Ok(feed) => {
                        urls.insert(*id, feed.url);
                    }
                    Err(lumen_store::StoreError::NotFound) => continue,
                    Err(e) => return Err(e.into()),
                }
            }
            feed_urls.extend(urls.get(id).cloned());
        }
        lists.push(ExportList { list, feed_urls });
    }
    let body = DataExport {
        format: "lumen-export",
        version: 1,
        exported_at: Utc::now(),
        account: ExportAccount {
            email: user.email,
            name: user.name,
            created_at: user.created_at,
        },
        subscriptions_opml,
        folders,
        subscriptions,
        saved_entries: s.store.saved_entries(me.id, MAX_SAVED_ENTRIES).await?,
        rules: s
            .store
            .rules(me.id)
            .await?
            .into_iter()
            .map(Rule::from)
            .collect(),
        smart_folders: s
            .store
            .smart_folders(me.id)
            .await?
            .into_iter()
            .map(SmartFolder::from)
            .collect(),
        lists,
        preferences: s.store.preferences(me.id).await?.into(),
        highlights: s
            .store
            .highlights(
                me.id,
                &HighlightQuery {
                    limit: lumen_store::highlights::MAX_PER_USER,
                    ..Default::default()
                },
            )
            .await?,
    };
    let name = format!(
        "attachment; filename=\"lumen-export-{}.json\"",
        Utc::now().format("%Y-%m-%d")
    );
    let mut resp = Json(body).into_response();
    resp.headers_mut().insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&name).expect("ASCII"),
    );
    tracing::info!(user = me.id, "data exported");
    Ok(resp)
}
