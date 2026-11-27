//! Rules (automatic actions): CRUD, a preview against one entry, "run on
//! existing entries", the per-user cache of compiled rules, and the rewrites
//! applied when entries are served.
//!
//! Where rules act:
//!
//! - **New entries** (the refresh worker, `lumen-server::refresh`): state
//!   actions are written to the subscriber's `entry_states`; notify actions
//!   become [`Event::Notify`].
//! - **Serving entries** (this module): rewrites change the title, summary
//!   and content a user is sent, never the shared stored entry. Search and
//!   conditions therefore see the original text.
//! - **Run on existing** applies only state actions to the newest
//!   [`RUN_LIMIT`] visible entries in the rule's scope.

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use chrono::{DateTime, Utc};
use lumen_core::{
    ViewType,
    rules::{
        Action, CompiledRule, Conditions, EntryCtx, Field, InvalidRule, RewriteFields, RuleScope,
        RuleTrigger, SourceCtx, matching, outcome, rewrite, validate,
    },
};
use lumen_store::{
    Entry, EntrySummary, RuleEffect, RuleEntry, RuleInput, RuleSource, ScanQuery, Store,
    StoreResult,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{
    AppState,
    auth::CurrentUser,
    error::{ApiError, ApiResult, ErrorBody},
    events::Event,
};

/// Entries "run on existing" looks at, newest first.
pub const RUN_LIMIT: usize = 5000;
/// Rows fetched per query while scanning.
const SCAN_BATCH: i64 = 500;
/// Users whose compiled rules are kept; past this the cache starts over.
const MAX_CACHED_USERS: usize = 10_000;

// ── Compiled rules, cached per user ─────────────────────────────────────────

/// One user's enabled rules, compiled, in the order they run.
#[derive(Debug, Default)]
pub struct UserRules {
    pub rules: Vec<CompiledRule>,
}

impl UserRules {
    /// Whether any rule acts when an entry arrives (state or notify).
    pub fn acts_on_arrival(&self) -> bool {
        self.rules.iter().any(CompiledRule::acts_on_arrival)
    }

    /// Whether any rule rewrites text.
    pub fn has_rewrites(&self) -> bool {
        self.rules.iter().any(CompiledRule::has_rewrites)
    }

    /// Whether any rule's conditions look at the entry's content.
    pub fn needs_content(&self) -> bool {
        self.rules.iter().any(|r| r.conditions().needs_content())
    }
}

/// Compiled rules per user, loaded on first use and dropped whenever that
/// user's rules change. Shared by the API and the refresh worker. One
/// process only: several replicas would need to broadcast invalidations.
#[derive(Debug, Clone, Default)]
pub struct RuleCache(Arc<CacheInner>);

#[derive(Debug, Default)]
struct CacheInner {
    users: Mutex<HashMap<i64, Arc<UserRules>>>,
    /// Bumped on every invalidation, so a load that raced with one isn't
    /// cached.
    generation: AtomicU64,
}

impl RuleCache {
    /// The user's enabled rules. Rows that no longer compile (only possible
    /// by editing the database) are skipped with a warning.
    pub async fn get(&self, store: &Store, user_id: i64) -> StoreResult<Arc<UserRules>> {
        if let Some(set) = self.lock().get(&user_id) {
            return Ok(set.clone());
        }
        let generation = self.0.generation.load(Ordering::SeqCst);
        let rules = store
            .enabled_rules(user_id)
            .await?
            .iter()
            .filter_map(|r| {
                compile_stored(r)
                    .inspect_err(|e| {
                        tracing::warn!(rule_id = r.id, error = %e, "skipping an invalid rule");
                    })
                    .ok()
            })
            .collect();
        let set = Arc::new(UserRules { rules });
        let mut users = self.lock();
        if self.0.generation.load(Ordering::SeqCst) == generation {
            if users.len() >= MAX_CACHED_USERS {
                users.clear();
            }
            users.insert(user_id, set.clone());
        }
        Ok(set)
    }

    /// Forgets the user's compiled rules (call after any change to them).
    pub fn invalidate(&self, user_id: i64) {
        let mut users = self.lock();
        self.0.generation.fetch_add(1, Ordering::SeqCst);
        users.remove(&user_id);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<i64, Arc<UserRules>>> {
        self.0.users.lock().unwrap_or_else(|e| e.into_inner())
    }
}

fn stored_scope(r: &lumen_store::Rule) -> RuleScope {
    match (r.scope_folder_id, r.scope_feed_id) {
        (Some(id), _) => RuleScope::Folder { id },
        (None, Some(id)) => RuleScope::Feed { id },
        (None, None) => RuleScope::All,
    }
}

fn stored_parts(r: &lumen_store::Rule) -> Result<(Conditions, Vec<Action>), InvalidRule> {
    let conditions = serde_json::from_value(r.conditions.clone())
        .map_err(|e| InvalidRule(format!("stored conditions don't parse: {e}")))?;
    let actions = serde_json::from_value(r.actions.clone())
        .map_err(|e| InvalidRule(format!("stored actions don't parse: {e}")))?;
    Ok((conditions, actions))
}

/// Compiles a stored rule.
pub fn compile_stored(r: &lumen_store::Rule) -> Result<CompiledRule, InvalidRule> {
    let (conditions, actions) = stored_parts(r)?;
    CompiledRule::compile(r.id, stored_scope(r), &conditions, actions)
}

// ── Contexts for the engine ─────────────────────────────────────────────────

/// A user's subscription as the engine sees it.
pub fn source_ctx(s: &RuleSource) -> SourceCtx {
    SourceCtx {
        feed_id: s.feed_id,
        title: s.title.clone(),
        feed_url: s.feed_url.clone(),
        site_url: s.site_url.clone().unwrap_or_default(),
        view: ViewType::from_i64(i64::from(s.view_type)),
        folder_ids: s.folder_ids.clone(),
        folder_names: s.folder_names.clone(),
    }
}

/// The user's subscriptions by feed id.
pub(crate) async fn user_sources(s: &AppState, user_id: i64) -> ApiResult<HashMap<i64, SourceCtx>> {
    Ok(s.store
        .rule_sources(user_id)
        .await?
        .iter()
        .map(|src| (src.feed_id, source_ctx(src)))
        .collect())
}

/// The context of an entry from a feed the user no longer follows (a saved
/// entry): only its feed id and title are known.
fn orphan_source(feed_id: i64, feed_title: &str) -> SourceCtx {
    SourceCtx {
        feed_id,
        title: feed_title.to_owned(),
        ..Default::default()
    }
}

/// A new entry as the engine sees it (unread, unstarred). `with_content`
/// converts the HTML to text, which only content conditions need.
pub fn new_entry_ctx(e: &RuleEntry, with_content: bool) -> EntryCtx {
    let (media_count, attachment_secs) = EntryCtx::media_stats(&e.media, &e.attachments);
    EntryCtx {
        title: e.title.clone().unwrap_or_default(),
        content: if with_content {
            EntryCtx::content_text(e.content_html.as_deref(), e.summary.as_deref())
        } else {
            String::new()
        },
        url: e.url.clone().unwrap_or_default(),
        author: e.author.clone().unwrap_or_default(),
        categories: e.categories.clone(),
        media_count,
        attachment_secs,
        read: false,
        starred: false,
    }
}

/// An entry the user can see, with their state. Pass `content_html` only
/// when a condition needs it.
pub(crate) fn entry_ctx(e: &Entry, with_content: bool) -> EntryCtx {
    let sum = &e.summary;
    let (media_count, attachment_secs) = EntryCtx::media_stats(&sum.media, &e.attachments);
    EntryCtx {
        title: sum.title.clone().unwrap_or_default(),
        content: if with_content {
            EntryCtx::content_text(e.content_html.as_deref(), sum.summary.as_deref())
        } else {
            String::new()
        },
        url: sum.url.clone().unwrap_or_default(),
        author: sum.author.clone().unwrap_or_default(),
        categories: e.categories.clone(),
        media_count,
        attachment_secs,
        read: sum.read_at.is_some(),
        starred: sum.starred_at.is_some(),
    }
}

/// The rule contexts of a scanned batch. Turning content HTML into text is
/// CPU-heavy, so with content it runs on a blocking thread, keeping the
/// async workers free.
pub(crate) async fn batch_contexts(
    batch: Vec<Entry>,
    with_content: bool,
) -> ApiResult<(Vec<Entry>, Vec<EntryCtx>)> {
    if !with_content {
        let ctxs = batch.iter().map(|e| entry_ctx(e, false)).collect();
        return Ok((batch, ctxs));
    }
    tokio::task::spawn_blocking(move || {
        let ctxs = batch.iter().map(|e| entry_ctx(e, true)).collect();
        (batch, ctxs)
    })
    .await
    .map_err(ApiError::internal)
}

pub(crate) fn source_for<'a>(
    sources: &'a HashMap<i64, SourceCtx>,
    orphans: &'a mut HashMap<i64, SourceCtx>,
    sum: &EntrySummary,
) -> &'a SourceCtx {
    match sources.get(&sum.feed_id) {
        Some(src) => src,
        None => orphans
            .entry(sum.feed_id)
            .or_insert_with(|| orphan_source(sum.feed_id, &sum.feed_title)),
    }
}

// ── Rewrites when serving ───────────────────────────────────────────────────

fn rewrite_rules(rules: &UserRules) -> Vec<&CompiledRule> {
    rules.rules.iter().filter(|r| r.has_rewrites()).collect()
}

/// Applies the user's rewrites to timeline rows. Costs nothing unless the
/// user has a rewrite rule; then one query for their subscriptions and, if
/// a condition needs content, categories or durations, one for those.
pub async fn rewrite_summaries(
    s: &AppState,
    user_id: i64,
    entries: &mut [EntrySummary],
) -> ApiResult<()> {
    if entries.is_empty() {
        return Ok(());
    }
    let rules = s.rules.get(&s.store, user_id).await?;
    let rewriters = rewrite_rules(&rules);
    if rewriters.is_empty() {
        return Ok(());
    }
    let sources = user_sources(s, user_id).await?;
    let mut orphans = HashMap::new();
    let needs_details = rewriters.iter().any(|r| {
        let c = r.conditions();
        c.uses(Field::EntryContent)
            || c.uses(Field::EntryCategory)
            || c.uses(Field::AttachmentDuration)
    });
    let details: HashMap<i64, RuleEntry> = if needs_details {
        let ids: Vec<i64> = entries.iter().map(|e| e.id).collect();
        s.store
            .rule_entries(&ids)
            .await?
            .into_iter()
            .map(|e| (e.id, e))
            .collect()
    } else {
        HashMap::new()
    };
    let with_content = rewriters.iter().any(|r| r.conditions().needs_content());
    for sum in entries.iter_mut() {
        let detail = details.get(&sum.id);
        let (media_count, attachment_secs) = EntryCtx::media_stats(
            &sum.media,
            detail.map_or(&serde_json::Value::Null, |d| &d.attachments),
        );
        let ctx = EntryCtx {
            title: sum.title.clone().unwrap_or_default(),
            content: if with_content {
                EntryCtx::content_text(
                    detail.and_then(|d| d.content_html.as_deref()),
                    sum.summary.as_deref(),
                )
            } else {
                String::new()
            },
            url: sum.url.clone().unwrap_or_default(),
            author: sum.author.clone().unwrap_or_default(),
            categories: detail.map(|d| d.categories.clone()).unwrap_or_default(),
            media_count,
            attachment_secs,
            read: sum.read_at.is_some(),
            starred: sum.starred_at.is_some(),
        };
        let src = source_for(&sources, &mut orphans, sum);
        let matched: Vec<&CompiledRule> = rewriters
            .iter()
            .copied()
            .filter(|r| r.matches(src, &ctx))
            .collect();
        if !matched.is_empty() {
            rewrite(
                matched,
                RewriteFields {
                    title: &mut sum.title,
                    summary: &mut sum.summary,
                    // Social-view rows carry their content (`inline_html`).
                    content_html: Some(&mut sum.inline_html),
                },
            );
        }
    }
    Ok(())
}

/// Applies the user's rewrites to one entry for the reader.
pub async fn rewrite_entry(s: &AppState, user_id: i64, entry: &mut Entry) -> ApiResult<()> {
    let rules = s.rules.get(&s.store, user_id).await?;
    let rewriters = rewrite_rules(&rules);
    if rewriters.is_empty() {
        return Ok(());
    }
    let src = s
        .store
        .rule_sources_for_feed(entry.summary.feed_id, &[user_id])
        .await?
        .first()
        .map(source_ctx)
        .unwrap_or_else(|| orphan_source(entry.summary.feed_id, &entry.summary.feed_title));
    let ctx = entry_ctx(
        entry,
        rewriters.iter().any(|r| r.conditions().needs_content()),
    );
    let matched: Vec<&CompiledRule> = rewriters
        .into_iter()
        .filter(|r| r.matches(&src, &ctx))
        .collect();
    if !matched.is_empty() {
        let Entry {
            summary,
            content_html,
            content_full,
            ..
        } = entry;
        rewrite(
            matched.iter().copied(),
            RewriteFields {
                title: &mut summary.title,
                summary: &mut summary.summary,
                content_html: Some(content_html),
            },
        );
        // The full-text article reads the same way; title and summary were
        // done above, so this pass only touches the HTML.
        if content_full.is_some() {
            rewrite(
                matched,
                RewriteFields {
                    title: &mut None,
                    summary: &mut None,
                    content_html: Some(content_full),
                },
            );
        }
    }
    Ok(())
}

/// The title a user sees for a new entry (their matching title rewrites
/// applied), for notifications.
pub fn rewritten_title(
    rules: &UserRules,
    src: &SourceCtx,
    ctx: &EntryCtx,
    title: Option<String>,
) -> Option<String> {
    let matched: Vec<&CompiledRule> = rules
        .rules
        .iter()
        .filter(|r| r.has_rewrites() && r.matches(src, ctx))
        .collect();
    let mut title = title;
    if !matched.is_empty() {
        rewrite(
            matched,
            RewriteFields {
                title: &mut title,
                summary: &mut None,
                content_html: None,
            },
        );
    }
    title
}

// ── API types ───────────────────────────────────────────────────────────────

/// A rule. Conditions, actions and scope use the shapes in `RuleBody`.
#[derive(Debug, Serialize, ToSchema)]
pub struct Rule {
    pub id: i64,
    pub name: String,
    pub enabled: bool,
    /// Rules run in this order (ascending).
    pub sort_order: f64,
    pub trigger: RuleTrigger,
    pub scope: RuleScope,
    pub conditions: Conditions,
    pub actions: Vec<Action>,
    pub created_at: DateTime<Utc>,
    /// Also the version: send it back as `updated_at` when saving.
    pub updated_at: DateTime<Utc>,
}

impl From<lumen_store::Rule> for Rule {
    fn from(r: lumen_store::Rule) -> Self {
        let (conditions, actions) = stored_parts(&r).unwrap_or_else(|e| {
            tracing::warn!(rule_id = r.id, error = %e, "a stored rule doesn't parse");
            (Conditions::default(), Vec::new())
        });
        Rule {
            id: r.id,
            name: r.name.clone(),
            enabled: r.enabled,
            sort_order: r.sort_order,
            trigger: RuleTrigger::parse(&r.trigger).unwrap_or_default(),
            scope: stored_scope(&r),
            conditions,
            actions,
            created_at: r.created_at,
            updated_at: r.updated_at,
        }
    }
}

fn yes() -> bool {
    true
}

/// A rule to create, or to replace an existing one with.
#[derive(Debug, Deserialize, ToSchema)]
pub struct RuleBody {
    /// 1 to 200 characters.
    pub name: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub trigger: RuleTrigger,
    /// Default: all subscriptions.
    #[serde(default)]
    pub scope: RuleScope,
    /// Default: no conditions (every entry in scope).
    #[serde(default)]
    pub conditions: Conditions,
    /// At least one, at most 20.
    pub actions: Vec<Action>,
    /// Default: after the others (create) or unchanged (update).
    pub sort_order: Option<f64>,
    /// Updates only: the `updated_at` you loaded. If the rule changed since
    /// (another device), the answer is 409 and nothing is saved. Leave it out
    /// to overwrite.
    pub updated_at: Option<DateTime<Utc>>,
}

impl RuleBody {
    fn into_input(self) -> ApiResult<RuleInput> {
        validate(&self.name, &self.conditions, &self.actions)
            .map_err(|e| ApiError::invalid(e.0))?;
        if self.sort_order.is_some_and(|o| !o.is_finite()) {
            return Err(ApiError::invalid("sort_order must be a number"));
        }
        let (scope_folder_id, scope_feed_id) = match self.scope {
            RuleScope::All => (None, None),
            RuleScope::Folder { id } => (Some(id), None),
            RuleScope::Feed { id } => (None, Some(id)),
        };
        Ok(RuleInput {
            name: self.name,
            enabled: self.enabled,
            sort_order: self.sort_order,
            trigger: self.trigger.as_str().to_owned(),
            scope_folder_id,
            scope_feed_id,
            conditions: serde_json::to_value(&self.conditions).map_err(ApiError::internal)?,
            actions: serde_json::to_value(&self.actions).map_err(ApiError::internal)?,
            version: self.updated_at,
        })
    }
}

/// Conditions (and optionally actions) to try on one entry, for the editor's
/// preview. Nothing is saved or changed.
#[derive(Debug, Deserialize, ToSchema)]
pub struct RuleTest {
    /// An entry you can see.
    pub entry_id: i64,
    #[serde(default)]
    pub scope: RuleScope,
    #[serde(default)]
    pub conditions: Conditions,
    /// Rewrite actions here are applied to the preview; others are ignored.
    #[serde(default)]
    pub actions: Vec<Action>,
}

/// The entry's text after the rule's rewrites.
#[derive(Debug, Serialize, ToSchema)]
pub struct RewritePreview {
    pub title: Option<String>,
    pub summary: Option<String>,
    pub content_html: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RuleTestResult {
    /// The entry's feed is in the scope.
    pub in_scope: bool,
    /// In scope and the conditions match.
    pub matched: bool,
    /// When it matched and there are rewrite actions.
    pub rewritten: Option<RewritePreview>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RuleRun {
    /// Entries looked at (newest first, at most 5,000).
    pub checked: usize,
    /// Entries the rule matched and changed.
    pub matched: usize,
}

// ── Handlers ────────────────────────────────────────────────────────────────

/// Your rules, in the order they run.
#[utoipa::path(get, path = "/api/v1/rules", tag = "rules",
    responses((status = 200, body = Vec<Rule>)))]
pub async fn list_rules(State(s): State<AppState>, me: CurrentUser) -> ApiResult<Json<Vec<Rule>>> {
    Ok(Json(
        s.store
            .rules(me.id)
            .await?
            .into_iter()
            .map(Rule::from)
            .collect(),
    ))
}

#[utoipa::path(get, path = "/api/v1/rules/{id}", tag = "rules", params(("id" = i64, Path)),
    responses((status = 200, body = Rule), (status = 404, body = ErrorBody)))]
pub async fn get_rule(
    State(s): State<AppState>,
    me: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<Json<Rule>> {
    Ok(Json(s.store.rule(me.id, id).await?.into()))
}

/// Create a rule. It runs on entries that arrive from now on; use
/// `POST /api/v1/rules/{id}/run` for existing ones.
#[utoipa::path(post, path = "/api/v1/rules", tag = "rules", request_body = RuleBody,
    responses((status = 201, body = Rule), (status = 422, body = ErrorBody)))]
pub async fn create_rule(
    State(s): State<AppState>,
    me: CurrentUser,
    Json(body): Json<RuleBody>,
) -> ApiResult<(StatusCode, Json<Rule>)> {
    let input = body.into_input()?;
    let rule = s.store.create_rule(me.id, &input).await?;
    s.rules.invalidate(me.id);
    Ok((StatusCode::CREATED, Json(rule.into())))
}

/// Replace a rule. Send the `updated_at` you loaded: if the rule changed
/// since, the answer is 409 (`stale`) and nothing is saved.
#[utoipa::path(put, path = "/api/v1/rules/{id}", tag = "rules", params(("id" = i64, Path)),
    request_body = RuleBody,
    responses((status = 200, body = Rule), (status = 404, body = ErrorBody),
              (status = 409, body = ErrorBody), (status = 422, body = ErrorBody)))]
pub async fn update_rule(
    State(s): State<AppState>,
    me: CurrentUser,
    Path(id): Path<i64>,
    Json(body): Json<RuleBody>,
) -> ApiResult<Json<Rule>> {
    let input = body.into_input()?;
    let rule = s.store.update_rule(me.id, id, &input).await?;
    s.rules.invalidate(me.id);
    Ok(Json(rule.into()))
}

#[utoipa::path(delete, path = "/api/v1/rules/{id}", tag = "rules", params(("id" = i64, Path)),
    responses((status = 204), (status = 404, body = ErrorBody)))]
pub async fn delete_rule(
    State(s): State<AppState>,
    me: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    s.store.delete_rule(me.id, id).await?;
    s.rules.invalidate(me.id);
    Ok(StatusCode::NO_CONTENT)
}

/// Try conditions (and rewrites) on one entry without saving anything.
#[utoipa::path(post, path = "/api/v1/rules/test", tag = "rules", request_body = RuleTest,
    responses((status = 200, body = RuleTestResult), (status = 404, body = ErrorBody),
              (status = 422, body = ErrorBody)))]
pub async fn test_rule(
    State(s): State<AppState>,
    me: CurrentUser,
    Json(body): Json<RuleTest>,
) -> ApiResult<Json<RuleTestResult>> {
    let rule = CompiledRule::preview(0, body.scope, &body.conditions, body.actions)
        .map_err(|e| ApiError::invalid(e.0))?;
    let mut entry = s.store.entry(me.id, body.entry_id).await?;
    let src = s
        .store
        .rule_sources_for_feed(entry.summary.feed_id, &[me.id])
        .await?
        .first()
        .map(source_ctx)
        .unwrap_or_else(|| orphan_source(entry.summary.feed_id, &entry.summary.feed_title));
    let ctx = entry_ctx(&entry, rule.conditions().needs_content());
    let in_scope = rule.in_scope(&src);
    let matched = rule.matches(&src, &ctx);
    let rewritten = (matched && rule.has_rewrites()).then(|| {
        let Entry {
            summary,
            content_html,
            ..
        } = &mut entry;
        rewrite(
            [&rule],
            RewriteFields {
                title: &mut summary.title,
                summary: &mut summary.summary,
                content_html: Some(content_html),
            },
        );
        RewritePreview {
            title: summary.title.take(),
            summary: summary.summary.take(),
            content_html: content_html.take(),
        }
    });
    Ok(Json(RuleTestResult {
        in_scope,
        matched,
        rewritten,
    }))
}

/// Apply a rule's state actions (read, star, read later, hide) to your
/// newest 5,000 visible entries in its scope. Notify and rewrite actions
/// are not part of it: notifications are for new entries, and rewrites
/// already apply to everything you are shown.
#[utoipa::path(post, path = "/api/v1/rules/{id}/run", tag = "rules", params(("id" = i64, Path)),
    responses((status = 200, body = RuleRun), (status = 404, body = ErrorBody),
              (status = 422, body = ErrorBody)))]
pub async fn run_rule(
    State(s): State<AppState>,
    me: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<Json<RuleRun>> {
    let stored = s.store.rule(me.id, id).await?;
    let rule = compile_stored(&stored).map_err(|e| ApiError::invalid(e.0))?;
    if !rule.actions.iter().any(Action::is_state) {
        return Err(ApiError::invalid(
            "this rule has no read, star, read later or hide action to apply",
        ));
    }
    let sources = user_sources(&s, me.id).await?;
    let mut orphans = HashMap::new();
    let (feed_id, folder_id) = match rule.scope {
        RuleScope::All => (None, None),
        RuleScope::Folder { id } => (None, Some(id)),
        RuleScope::Feed { id } => (Some(id), None),
    };
    let mut scan = ScanQuery {
        feed_id,
        folder_id,
        limit: SCAN_BATCH,
        with_content: rule.conditions().needs_content(),
        ..Default::default()
    };
    let o = outcome([&rule]);
    let mut checked = 0;
    let mut effects = Vec::new();
    while checked < RUN_LIMIT {
        scan.limit = SCAN_BATCH.min(i64::try_from(RUN_LIMIT - checked).unwrap_or(SCAN_BATCH));
        let batch = s.store.scan_entries(me.id, &scan).await?;
        let Some(last) = batch.last() else { break };
        scan.before = Some((last.summary.sort_at, last.summary.id));
        let full = batch.len() as i64 == scan.limit;
        checked += batch.len();
        let (batch, ctxs) = batch_contexts(batch, scan.with_content).await?;
        for (e, ctx) in batch.iter().zip(&ctxs) {
            let src = source_for(&sources, &mut orphans, &e.summary);
            if rule.matches(src, ctx) {
                effects.push(RuleEffect {
                    entry_id: e.summary.id,
                    read: o.mark_read,
                    star: o.star,
                    read_later: o.read_later,
                    hide: o.hide,
                });
            }
        }
        if !full {
            break;
        }
    }
    let matched = effects.len();
    if !s
        .store
        .apply_rule_effects(me.id, &effects)
        .await?
        .is_empty()
    {
        s.events.send(me.id, Event::EntriesBulkChanged);
    }
    Ok(Json(RuleRun { checked, matched }))
}

/// Evaluates new entries of a feed against `rules` for one user and returns
/// the state changes and the entries to notify about. `entries` and `ctxs`
/// are parallel.
pub fn evaluate_new(
    rules: &UserRules,
    src: &SourceCtx,
    entries: &[RuleEntry],
    ctxs: &[EntryCtx],
) -> (Vec<RuleEffect>, Vec<usize>) {
    let mut effects = Vec::new();
    let mut notify = Vec::new();
    for (n, (e, ctx)) in entries.iter().zip(ctxs).enumerate() {
        let o = outcome(matching(&rules.rules, src, ctx));
        if o.changes_state() {
            effects.push(RuleEffect {
                entry_id: e.id,
                read: o.mark_read,
                star: o.star,
                read_later: o.read_later,
                hide: o.hide,
            });
        }
        if o.notify {
            notify.push(n);
        }
    }
    (effects, notify)
}
