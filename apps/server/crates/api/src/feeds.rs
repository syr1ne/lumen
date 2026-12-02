//! Finding feeds and moving libraries in and out: discovery, the feed
//! address rules, and OPML import / export.

use std::collections::{HashMap, HashSet};

use axum::{
    Json,
    extract::{Query, State},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use lumen_core::{
    RsshubSettings, SourceError, ViewType, discover_input,
    opml::{self, OpmlDoc, OpmlFeed, OpmlLayout, OpmlNode},
    resolve_input, rsshub,
    sites::RsshubFailureKind,
};
use lumen_store::{Folder, NewSubscription, StoreError, Subscription};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::{
    AppState,
    auth::CurrentUser,
    discovery::SCRAPE_SCHEME,
    error::{ApiError, ApiResult, ErrorBody},
    events::Event,
    hidden::require_unlocked,
    jobs,
    library::{custom_title, feed_limit_error, load_library, normalize_feed_url},
    settings::ServerSettings,
};

/// Largest OPML upload accepted.
pub const OPML_LIMIT: usize = 5 * 1024 * 1024;
/// Largest JSON request carrying an OPML document (escaping can grow it).
pub const OPML_JSON_LIMIT: usize = 2 * OPML_LIMIT;

#[derive(Debug, Deserialize, ToSchema)]
pub struct DiscoverRequest {
    /// A web page, feed URL, site name or `rsshub://` route.
    pub input: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct FeedCandidate {
    /// Pass this as `url` to `POST /api/v1/subscriptions`.
    pub url: String,
    pub title: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ImportFailure {
    pub url: String,
    pub reason: String,
}

#[derive(Debug, Default, Serialize, ToSchema)]
pub struct ImportReport {
    /// New subscriptions.
    pub added: u32,
    /// Feeds you already followed.
    pub existing: u32,
    pub failed: Vec<ImportFailure>,
}

pub(crate) fn source_error(e: SourceError) -> ApiError {
    match e {
        SourceError::Fetch(e) => ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "fetch_failed",
            format!("couldn't fetch it: {e}"),
        ),
        SourceError::Parse(e) => ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "not_a_feed",
            format!("that isn't a feed: {e}"),
        ),
        // The message is RSSHub's short explanation; clients put it in
        // their own sentence for the code (the full English one is logged).
        SourceError::Rsshub(f) => {
            tracing::debug!(kind = ?f.kind, "{}", f.message);
            let code = match f.kind {
                RsshubFailureKind::NotFound => "rsshub_not_found",
                RsshubFailureKind::NeedsSetup => "rsshub_needs_setup",
                RsshubFailureKind::Unavailable => "rsshub_failed",
                RsshubFailureKind::Blocked => "rsshub_blocked",
            };
            ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, code, f.detail)
        }
        other => ApiError::invalid(other.to_string()),
    }
}

/// The RSSHub settings in effect now (Settings › Server, else the
/// environment), fallbacks included; `rsshub_disabled` when the server has
/// no instance.
pub(crate) fn rsshub_settings(s: &AppState) -> ApiResult<RsshubSettings> {
    s.live.get().rsshub.clone().ok_or_else(|| {
        ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "rsshub_disabled",
            "this server has no RSSHub instance, so rsshub:// feeds can't be followed",
        )
    })
}

/// The address to store for what the user typed: popular-site profiles map
/// to their feed, `rsshub://` routes stay routes (only when the server has an
/// RSSHub instance) and so do addresses on an RSSHub instance (when it has
/// one), anything else must be an `http(s)` URL.
pub fn feed_address(s: &AppState, input: &str) -> ApiResult<String> {
    // `feed://…` (OPML files from some readers, links on some sites) is
    // the web address it wraps.
    let input = lumen_core::discover::without_feed_scheme(input);
    let resolved = resolve_input(input, s.rsshub().as_ref()).map_err(source_error)?;
    if resolved.route.is_some() {
        rsshub_settings(s)?;
        return Ok(resolved.stored_url());
    }
    normalize_feed_url(&resolved.stored_url())
}

/// Find the feeds a web page or site offers.
///
/// At most 30 lookups, previews and downloads a minute per account.
#[utoipa::path(post, path = "/api/v1/discover", tag = "library", request_body = DiscoverRequest,
    responses((status = 200, body = Vec<FeedCandidate>), (status = 422, body = ErrorBody),
        (status = 429, body = ErrorBody)))]
pub async fn discover(
    State(s): State<AppState>,
    me: CurrentUser,
    Json(body): Json<DiscoverRequest>,
) -> ApiResult<Json<Vec<FeedCandidate>>> {
    let input = body.input.trim();
    if input.is_empty() || input.len() > 2048 {
        return Err(ApiError::invalid("enter a web address"));
    }
    s.limits.take_fetch(me.id)?;
    if rsshub::parse_shorthand(input).is_some() {
        rsshub_settings(&s)?;
    }
    let candidates = discover_input(&s.fetcher, input, s.rsshub().as_ref())
        .await
        .map_err(source_error)?;
    Ok(Json(
        candidates
            .into_iter()
            .map(|c| FeedCandidate {
                url: c.url,
                title: c.title,
            })
            .collect(),
    ))
}

/// Import an OPML file (the request body). Folders are matched by name, so
/// importing the same file twice adds nothing.
#[utoipa::path(post, path = "/api/v1/opml", tag = "library",
    request_body(content = String, content_type = "text/x-opml"),
    responses((status = 200, body = ImportReport), (status = 422, body = ErrorBody)))]
pub async fn import_opml(
    State(s): State<AppState>,
    me: CurrentUser,
    body: String,
) -> ApiResult<Json<ImportReport>> {
    Ok(Json(import_doc(&s, &me, parse_opml(&body)?).await?))
}

fn parse_opml(text: &str) -> ApiResult<OpmlDoc> {
    if text.len() > OPML_LIMIT {
        return Err(ApiError::invalid("that OPML file is larger than 5 MB"));
    }
    opml::parse(text).map_err(|e| ApiError::invalid(format!("not a valid OPML file: {e}")))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct OpmlImportRequest {
    /// The OPML document (at most 5 MB); `opml` from the preview for one
    /// downloaded from an address.
    pub opml: String,
    /// Import only these feeds: `url`s from the preview (the `xmlUrl`s as
    /// written in the file). Absent: every feed.
    pub include: Option<Vec<String>>,
}

/// Import the chosen feeds of an OPML document.
///
/// Like `POST /api/v1/opml`, with an include list from
/// `POST /api/v1/opml/preview`: only folders that hold a chosen feed are
/// created.
#[utoipa::path(post, path = "/api/v1/opml/import", tag = "library",
    request_body = OpmlImportRequest,
    responses((status = 200, body = ImportReport), (status = 422, body = ErrorBody)))]
pub async fn import_opml_selected(
    State(s): State<AppState>,
    me: CurrentUser,
    Json(body): Json<OpmlImportRequest>,
) -> ApiResult<Json<ImportReport>> {
    let mut doc = parse_opml(&body.opml)?;
    if let Some(include) = body.include {
        // Each chosen address once: a later copy (the preview's
        // "duplicate") would otherwise create its folder for nothing.
        let left = std::cell::RefCell::new(include.into_iter().collect::<HashSet<String>>());
        doc.root = opml::retain_feeds(doc.root, &|u| left.borrow_mut().remove(u));
    }
    Ok(Json(import_doc(&s, &me, doc).await?))
}

/// Imports a document. A folder holds one category, so the file's folders
/// are made per category, as the feeds inside need them: a folder with
/// articles and videos becomes two folders of the same name. Folders that
/// hold no feed aren't made.
async fn import_doc(s: &AppState, me: &CurrentUser, doc: OpmlDoc) -> ApiResult<ImportReport> {
    let user_id = me.id;
    let mut report = ImportReport::default();
    let mut made: HashMap<(Vec<String>, i16), i64> = HashMap::new();
    // The feed cap, read once rather than twice per feed.
    let mut cap = FeedCap {
        max: ServerSettings::load(s).await?.max_feeds_per_user,
        count: s.store.subscription_count(user_id).await?,
    };
    // In document order, depth first: folders are made, and feeds placed,
    // in the file's order, and a feed listed twice goes where it is first
    // (as the preview says).
    let mut stack: Vec<(std::vec::IntoIter<OpmlNode>, Vec<String>)> =
        vec![(doc.root.into_iter(), Vec::new())];
    while let Some((nodes, path)) = stack.last_mut() {
        let Some(node) = nodes.next() else {
            stack.pop();
            continue;
        };
        match node {
            OpmlNode::Folder { name, children } => {
                let mut inner = path.clone();
                inner.push(name);
                stack.push((children.into_iter(), inner));
            }
            OpmlNode::Feed(feed) => {
                let view = feed
                    .view
                    .map_or(0, |v| i16::try_from(v.as_i64()).unwrap_or(0));
                // Checked before anything is stored, so a refused feed
                // leaves no folder and no unfollowed feed row behind.
                let result = match check_import(s, user_id, &feed, &cap).await {
                    Ok(Some(url)) => {
                        let folder = import_folder(s, me, path, view, &mut made).await?;
                        let title = seed_title(&feed);
                        import_feed(s, user_id, folder, &url, title, view, &mut cap).await
                    }
                    Ok(None) => Ok(false),
                    Err(e) => Err(e),
                };
                match result {
                    Ok(true) => report.added += 1,
                    // A hidden feed counts here even while locked,
                    // as `POST /subscriptions` answers 409 (ADR 0018).
                    Ok(false) => report.existing += 1,
                    Err(e) => report.failed.push(ImportFailure {
                        url: feed.xml_url.clone(),
                        reason: e,
                    }),
                }
            }
        }
    }
    s.events.send(user_id, Event::LibraryChanged);
    Ok(report)
}

/// The folder at `path` (names from the top) in `category`, made where
/// missing. A folder this session can't see is never reused (one of its
/// own is made, and found again by the next import).
async fn import_folder(
    s: &AppState,
    me: &CurrentUser,
    path: &[String],
    category: i16,
    made: &mut HashMap<(Vec<String>, i16), i64>,
) -> ApiResult<Option<i64>> {
    let mut parent = None;
    for depth in 1..=path.len() {
        let key = (path[..depth].to_vec(), category);
        if let Some(&id) = made.get(&key) {
            parent = Some(id);
            continue;
        }
        let name = import_folder_name(&path[depth - 1]);
        let folder = s
            .store
            .ensure_folder(me.id, parent, &name, category, me.hidden_unlocked)
            .await?;
        made.insert(key, folder.id);
        parent = Some(folder.id);
    }
    Ok(parent)
}

/// A folder name from a file as the store takes it (without control
/// characters, at most 200 characters), "Untitled" when nothing is left:
/// a name the store refuses would stop the whole import halfway.
fn import_folder_name(raw: &str) -> String {
    let cleaned: String = raw.chars().filter(|c| !c.is_control()).collect();
    let name: String = cleaned.trim().chars().take(200).collect();
    if name.trim().is_empty() {
        "Untitled".to_owned()
    } else {
        name
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct OpmlPreviewRequest {
    /// The OPML document (at most 5 MB)…
    pub opml: Option<String>,
    /// …or its address, downloaded now (at most 5 MB, through the SSRF
    /// guard).
    pub url: Option<String>,
}

/// What importing a feed would do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum OpmlFeedStatus {
    /// Not followed yet: importing adds it.
    New,
    /// You already follow it.
    Subscribed,
    /// The same feed appears earlier in the file.
    Duplicate,
    /// It can't be followed (`reason` says why).
    Invalid,
}

/// A folder in the file. Folders come before their contents.
#[derive(Debug, Serialize, ToSchema)]
pub struct OpmlPreviewFolder {
    /// Its index in `folders`.
    pub id: usize,
    pub name: String,
    /// The folder it is in (an index in `folders`); absent: the top level.
    pub parent: Option<usize>,
}

/// A feed in the file.
#[derive(Debug, Serialize, ToSchema)]
pub struct OpmlPreviewFeed {
    /// The address as written in the file: pass it in `include`.
    pub url: String,
    pub title: Option<String>,
    pub html_url: Option<String>,
    /// The folder it is in (an index in `folders`); absent: the top level.
    pub folder: Option<usize>,
    pub status: OpmlFeedStatus,
    /// Why it can't be followed, for `invalid`.
    pub reason: Option<String>,
}

/// An OPML document's folders and feeds, checked against your library.
#[derive(Debug, Serialize, ToSchema)]
pub struct OpmlPreview {
    pub title: Option<String>,
    /// The document itself, to send back to `POST /api/v1/opml/import`.
    pub opml: String,
    pub folders: Vec<OpmlPreviewFolder>,
    /// Every feed, in document order.
    pub feeds: Vec<OpmlPreviewFeed>,
    /// Feeds importing would add.
    pub new_count: usize,
}

/// Preview an OPML import: its folders and feeds, and which you follow.
///
/// Send the document, or an address to download it from (rate limited with
/// the other previews: 30 a minute). Nothing is stored.
#[utoipa::path(post, path = "/api/v1/opml/preview", tag = "library",
    request_body = OpmlPreviewRequest,
    responses((status = 200, body = OpmlPreview), (status = 422, body = ErrorBody),
        (status = 429, body = ErrorBody)))]
pub async fn preview_opml(
    State(s): State<AppState>,
    me: CurrentUser,
    Json(body): Json<OpmlPreviewRequest>,
) -> ApiResult<Json<OpmlPreview>> {
    let text = match (body.opml, body.url) {
        (Some(text), _) => text,
        (None, Some(url)) => {
            if url.trim().is_empty() || url.len() > 2048 {
                return Err(ApiError::invalid("enter the OPML file's address"));
            }
            s.limits.take_fetch(me.id)?;
            opml::fetch_opml(&s.fetcher, &url).await.map_err(|e| {
                ApiError::new(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "fetch_failed",
                    e.to_string(),
                )
            })?
        }
        (None, None) => return Err(ApiError::invalid("send an OPML file or its address")),
    };
    let doc = parse_opml(&text)?;
    let followed: HashSet<String> = load_library(&s, me.id, me.hidden_unlocked)
        .await?
        .subscriptions
        .into_iter()
        .map(|sub| sub.url)
        .collect();
    let mut preview = OpmlPreview {
        title: doc.title.clone(),
        opml: String::new(),
        folders: vec![],
        feeds: vec![],
        new_count: 0,
    };
    let mut seen = HashSet::new();
    walk_preview(&s, &doc.root, None, &followed, &mut seen, &mut preview);
    preview.opml = text;
    Ok(Json(preview))
}

/// Adds `nodes` to the preview, depth-first in document order.
fn walk_preview(
    s: &AppState,
    nodes: &[OpmlNode],
    parent: Option<usize>,
    followed: &HashSet<String>,
    seen: &mut HashSet<String>,
    preview: &mut OpmlPreview,
) {
    for node in nodes {
        match node {
            OpmlNode::Folder { name, children } => {
                let id = preview.folders.len();
                preview.folders.push(OpmlPreviewFolder {
                    id,
                    name: name.clone(),
                    parent,
                });
                walk_preview(s, children, Some(id), followed, seen, preview);
            }
            OpmlNode::Feed(feed) => {
                let (status, reason) = match feed_address(s, &feed.xml_url) {
                    Err(e) => (OpmlFeedStatus::Invalid, Some(e.message().to_owned())),
                    Ok(url) if followed.contains(&url) => (OpmlFeedStatus::Subscribed, None),
                    Ok(url) if !seen.insert(url.clone()) => (OpmlFeedStatus::Duplicate, None),
                    Ok(_) => (OpmlFeedStatus::New, None),
                };
                if status == OpmlFeedStatus::New {
                    preview.new_count += 1;
                }
                preview.feeds.push(OpmlPreviewFeed {
                    url: feed.xml_url.clone(),
                    title: feed.title.clone(),
                    html_url: feed.html_url.clone(),
                    folder: parent,
                    status,
                    reason,
                });
            }
        }
    }
}

/// The account's feed cap during an import: its limit (0: none) and its
/// subscriptions so far.
struct FeedCap {
    max: u32,
    count: i64,
}

/// Whether one OPML feed can be added, without storing anything: its
/// address (`Ok(Some)`), `Ok(None)` when already subscribed, or `Err` with
/// the reason shown in the report (an unusable address, the feed cap).
async fn check_import(
    s: &AppState,
    user_id: i64,
    feed: &OpmlFeed,
    cap: &FeedCap,
) -> Result<Option<String>, String> {
    let url = feed_address(s, &feed.xml_url).map_err(|e| message(&e))?;
    if let Some(row) = s
        .store
        .feed_by_url(&url)
        .await
        .map_err(|e| message(&e.into()))?
        && s.store
            .subscription_for_feed(user_id, row.id)
            .await
            .map_err(|e| message(&e.into()))?
            .is_some()
    {
        return Ok(None);
    }
    if cap.max > 0 && cap.count >= i64::from(cap.max) {
        return Err(message(&feed_limit_error(cap.max)));
    }
    Ok(Some(url))
}

/// The name an OPML outline gives its feed, to show until the feed is
/// fetched (lu-12n): trimmed, at most 300 characters, and none when it is
/// only the address (exports name untitled feeds by their URL).
fn seed_title(feed: &OpmlFeed) -> Option<String> {
    feed.title
        .as_deref()
        .filter(|t| t.trim() != feed.xml_url)
        .and_then(custom_title)
}

/// Subscribes to one OPML feed that [`check_import`] accepted (`url` is its
/// address); a feed with no name yet takes `title` until it is fetched.
/// `Ok(false)` when already subscribed after all; `Err` carries the reason
/// shown in the report.
async fn import_feed(
    s: &AppState,
    user_id: i64,
    folder_id: Option<i64>,
    url: &str,
    title: Option<String>,
    view: i16,
    cap: &mut FeedCap,
) -> Result<bool, String> {
    let row = s
        .store
        .upsert_feed(url)
        .await
        .map_err(|e| message(&e.into()))?;
    if row.title.is_none()
        && let Some(title) = title
    {
        s.store
            .seed_feed_title(row.id, &title)
            .await
            .map_err(|e| message(&e.into()))?;
    }
    match s
        .store
        .subscribe(
            user_id,
            row.id,
            &NewSubscription {
                folder_id,
                custom_title: None,
                view_type: view,
            },
        )
        .await
    {
        Ok(_) => cap.count += 1,
        Err(StoreError::Conflict(_)) => return Ok(false),
        Err(e) => return Err(message(&e.into())),
    }
    if row.last_checked_at.is_none() {
        jobs::enqueue_refresh(s, row.id)
            .await
            .map_err(|e| message(&e))?;
    }
    Ok(true)
}

pub(crate) fn message(e: &ApiError) -> String {
    format!("{} ({})", e.code(), e.status().as_u16())
}

/// How exported OPML is arranged.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ExportLayout {
    /// Nested folders, as in Lumen.
    #[default]
    Folders,
    /// One folder per category (Articles, Social, …).
    Views,
    /// No folders.
    Flat,
}

/// How `rsshub://` feeds are written.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ExportRsshub {
    /// Full addresses on this server's instance (without its access key),
    /// for other readers.
    #[default]
    Url,
    /// `rsshub://route`, for Lumen and readers that know RSSHub.
    Route,
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct OpmlExportQuery {
    /// Export only this folder (with its subfolders).
    pub folder: Option<i64>,
    #[param(inline)]
    pub layout: Option<ExportLayout>,
    #[param(inline)]
    pub rsshub: Option<ExportRsshub>,
    /// Include hidden feeds and folders; needs hidden feeds unlocked (403
    /// `hidden_locked` otherwise).
    #[serde(default)]
    pub include_hidden: bool,
}

/// Export your subscriptions as OPML.
///
/// Nested folders by default; `layout` arranges them by category or drops the
/// folders, `folder` exports one folder, and `rsshub=route` keeps
/// `rsshub://` addresses. Page-to-feed feeds only work in Lumen and are left
/// out, and hidden feeds are unless `include_hidden` asks for them.
#[utoipa::path(get, path = "/api/v1/opml", tag = "library", params(OpmlExportQuery),
    responses((status = 200, content_type = "text/x-opml", body = String),
        (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn export_opml(
    State(s): State<AppState>,
    me: CurrentUser,
    Query(q): Query<OpmlExportQuery>,
) -> ApiResult<Response> {
    if q.include_hidden {
        require_unlocked(&me)?;
    }
    let library = load_library(&s, me.id, q.include_hidden).await?;
    let folders = library.folders;
    let subscriptions: Vec<Subscription> = library
        .subscriptions
        .into_iter()
        .filter(|sub| !sub.url.starts_with(SCRAPE_SCHEME))
        .collect();
    let opts = ExportOptions {
        rsshub: q.rsshub.unwrap_or_default(),
    };
    let (title, root) = match q.folder {
        Some(id) => {
            let folder = folders
                .iter()
                .find(|f| f.id == id)
                .ok_or_else(ApiError::not_found)?;
            (
                folder.name.clone(),
                vec![OpmlNode::Folder {
                    name: folder.name.clone(),
                    children: opml_level(&s, opts, Some(id), &folders, &subscriptions),
                }],
            )
        }
        None => (
            "Lumen subscriptions".to_owned(),
            opml_level(&s, opts, None, &folders, &subscriptions),
        ),
    };
    let doc = OpmlDoc {
        title: Some(title),
        root,
    };
    let doc = match q.layout.unwrap_or_default() {
        ExportLayout::Folders => doc,
        ExportLayout::Views => doc.arranged(OpmlLayout::Views),
        ExportLayout::Flat => doc.arranged(OpmlLayout::Flat),
    };
    let mut resp = opml::export(&doc).into_response();
    let headers = resp.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/x-opml; charset=utf-8"),
    );
    headers.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("attachment; filename=\"lumen.opml\""),
    );
    Ok(resp)
}

/// How feeds are written into OPML.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ExportOptions {
    pub(crate) rsshub: ExportRsshub,
}

/// The outlines inside `parent` (folders first, then feeds).
pub(crate) fn opml_level(
    s: &AppState,
    opts: ExportOptions,
    parent: Option<i64>,
    folders: &[Folder],
    subscriptions: &[Subscription],
) -> Vec<OpmlNode> {
    let mut nodes: Vec<OpmlNode> = folders
        .iter()
        .filter(|f| f.parent_id == parent)
        .map(|f| OpmlNode::Folder {
            name: f.name.clone(),
            children: opml_level(s, opts, Some(f.id), folders, subscriptions),
        })
        .collect();
    nodes.extend(
        subscriptions
            .iter()
            .filter(|sub| sub.folder_id == parent)
            .map(|sub| OpmlNode::Feed(opml_feed(s, opts, sub))),
    );
    nodes
}

/// A feed address as other readers can use it: an `rsshub://` route becomes
/// the configured instance's URL, never with the access key.
pub(crate) fn export_url(s: &AppState, url: &str) -> String {
    match (rsshub::parse_shorthand(url), &s.live.get().rsshub) {
        (Some(route), Some(settings)) => rsshub::route_url(&settings.url, &route),
        _ => url.to_owned(),
    }
}

fn opml_feed(s: &AppState, opts: ExportOptions, sub: &Subscription) -> OpmlFeed {
    OpmlFeed {
        xml_url: match opts.rsshub {
            ExportRsshub::Url => export_url(s, &sub.url),
            ExportRsshub::Route => sub.url.clone(),
        },
        title: Some(sub.title.clone()),
        html_url: sub.site_url.clone(),
        view: Some(ViewType::from_i64(i64::from(sub.view_type))),
    }
}
