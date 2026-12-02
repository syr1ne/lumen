//! "Export your data": one JSON download with everything an account holds,
//! so it can be kept or moved elsewhere. Subscriptions also come as OPML
//! (inside the JSON), which other readers import.
//!
//! Whole-server backups are `pg_dump`'s job (see `apps/server/README.md`);
//! this never reads another account's data.

use axum::{
    Json,
    extract::{Query, State},
    http::{HeaderValue, header},
    response::{IntoResponse, Response},
};
use chrono::{DateTime, Utc};
use lumen_core::opml::{self, OpmlDoc};
use lumen_store::{Folder, HiddenFeeds, HighlightQuery, ListedHighlight, SavedEntry, Subscription};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::{
    AppState,
    auth::CurrentUser,
    discovery::SCRAPE_SCHEME,
    error::{ApiResult, ErrorBody},
    feeds::{ExportOptions, opml_level},
    hidden::require_unlocked,
    library::load_library,
    preferences::Preferences,
    rules::{Rule, visible_rules},
};

/// Most saved entries in one export.
pub const MAX_SAVED_ENTRIES: i64 = 50_000;

#[derive(Debug, Serialize, ToSchema)]
pub struct ExportAccount {
    pub username: String,
    pub name: String,
    pub created_at: DateTime<Utc>,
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
    pub preferences: Preferences,
    /// Highlighted passages with their notes and entries, newest first.
    pub highlights: Vec<ListedHighlight>,
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ExportQuery {
    /// Include hidden feeds and folders, and what they hold. Needs hidden
    /// feeds unlocked (403 `hidden_locked` otherwise).
    #[serde(default)]
    pub include_hidden: bool,
}

/// Download everything in your account as one JSON file.
///
/// Subscriptions (also as OPML), folders, starred and read-later entries,
/// rules, preferences and highlights; hidden feeds and what they hold only
/// with `include_hidden`. Limited to a few exports an hour.
#[utoipa::path(get, path = "/api/v1/account/export", tag = "account", params(ExportQuery),
    responses(
        (status = 200, body = DataExport, description = "A JSON attachment"),
        (status = 403, body = ErrorBody),
        (status = 429, body = ErrorBody)))]
pub async fn export(
    State(s): State<AppState>,
    me: CurrentUser,
    Query(q): Query<ExportQuery>,
) -> ApiResult<Response> {
    if q.include_hidden {
        require_unlocked(&me)?;
    }
    s.limits.take_export(me.id)?;
    let user = s.store.user(me.id).await?;
    let library = load_library(&s, me.id, q.include_hidden).await?;
    let (folders, subscriptions) = (library.folders, library.subscriptions);
    // As `GET /opml`: page-to-feed feeds only work in Lumen (they are in
    // `subscriptions` below).
    let opml_subscriptions: Vec<Subscription> = subscriptions
        .iter()
        .filter(|sub| !sub.url.starts_with(SCRAPE_SCHEME))
        .cloned()
        .collect();
    let subscriptions_opml = opml::export(&OpmlDoc {
        title: Some("Lumen subscriptions".into()),
        root: opml_level(
            &s,
            ExportOptions::default(),
            None,
            &folders,
            &opml_subscriptions,
        ),
    });
    let body = DataExport {
        format: "lumen-export",
        // 2: two collections were removed (ADR 0017). 3: folders have a
        // category, `hide_from_all` became `hidden` (ADR 0018).
        version: 3,
        exported_at: Utc::now(),
        account: ExportAccount {
            username: user.username,
            name: user.name,
            created_at: user.created_at,
        },
        subscriptions_opml,
        folders,
        subscriptions,
        saved_entries: s
            .store
            .saved_entries(me.id, MAX_SAVED_ENTRIES, q.include_hidden)
            .await?,
        rules: visible_rules(&s, me.id, q.include_hidden)
            .await?
            .into_iter()
            .map(Rule::from)
            .collect(),
        preferences: s.store.preferences(me.id).await?.into(),
        highlights: s
            .store
            .highlights(
                me.id,
                &HighlightQuery {
                    limit: lumen_store::highlights::MAX_PER_USER,
                    hidden: if q.include_hidden {
                        HiddenFeeds::Include
                    } else {
                        HiddenFeeds::Exclude
                    },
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
