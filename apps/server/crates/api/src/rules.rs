//! Rules (automatic actions): CRUD, a preview against one entry or your
//! recent entries, "run on existing entries", import and export, the
//! per-user cache of compiled rules, and what is applied when entries are
//! served (rewrites, and the reader's open mode).
//!
//! Where rules act:
//!
//! - **New entries** (the refresh worker, `lumen-server::refresh`): state
//!   actions are written to the subscriber's `entry_states`; notify actions
//!   become [`Event::Notify`]; "fetch full text" queues the article fetch
//!   (stored once on the shared entry).
//! - **Serving entries** (this module): rewrites change the title, summary
//!   and content a user is sent, never the shared stored entry. Search and
//!   conditions therefore see the original text. "Fetch full text" and
//!   "open the website" set the entry's `open_mode` for the reader.
//! - **Run on existing** applies only state actions to the newest
//!   [`RUN_LIMIT`] visible entries in the rule's scope.

use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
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
    Entry, EntrySummary, OpenMode, RuleEffect, RuleEntry, RuleInput, RuleSource, ScanQuery, Store,
    StoreError, StoreResult, rules::MAX_RULES,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{
    AppState,
    auth::CurrentUser,
    error::{ApiError, ApiResult, ErrorBody},
    events::Event,
    hidden::ensure_entry_visible,
};

/// Entries "run on existing" looks at, newest first.
pub const RUN_LIMIT: usize = 5000;
/// Entries a preview looks at by default, and at most.
pub const PREVIEW_DEFAULT: usize = 500;
pub const PREVIEW_MAX: usize = 1000;
/// Matching titles a preview returns.
const PREVIEW_SAMPLES: usize = 5;
/// Most rules in one import.
pub const IMPORT_MAX: usize = 200;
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

    /// The rules that matter when serving an entry: rewrites and open modes.
    fn served(&self) -> Vec<&CompiledRule> {
        self.rules
            .iter()
            .filter(|r| r.has_rewrites() || r.sets_open_mode())
            .collect()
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
        let stored = Arc::new(store.enabled_rules(user_id).await?);
        let rules = {
            let stored = stored.clone();
            off_async(move || compile_enabled(&stored)).await
        }
        // The work never ran (the runtime is shutting down): do it here.
        .unwrap_or_else(|_| compile_enabled(&stored));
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

/// Compiles a user's stored rules; rows that no longer compile are skipped
/// with a warning.
fn compile_enabled(stored: &[lumen_store::Rule]) -> Vec<CompiledRule> {
    stored
        .iter()
        .filter_map(|r| {
            compile_stored(r)
                .inspect_err(|e| {
                    tracing::warn!(rule_id = r.id, error = %e, "skipping an invalid rule");
                })
                .ok()
        })
        .collect()
}

/// Runs `work` on a blocking thread, so the async workers stay free.
/// Compiling rules builds their regexes, which can take milliseconds each
/// (one rule may hold 70, an account 200 rules). A panic is passed on; the
/// error is the work never running (the runtime shutting down).
pub(crate) async fn off_async<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, tokio::task::JoinError> {
    match tokio::task::spawn_blocking(work).await {
        Err(e) if e.is_panic() => std::panic::resume_unwind(e.into_panic()),
        result => result,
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
    let mut details: HashMap<i64, RuleEntry> = if needs_details {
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
    // Turning a page of HTML into text is CPU work: off the async threads,
    // as for scans (`batch_contexts`). The HTML isn't needed after.
    let mut texts = if with_content {
        let pages: Vec<(Option<String>, Option<String>)> = entries
            .iter()
            .map(|sum| {
                let html = details.get_mut(&sum.id).and_then(|d| d.content_html.take());
                (html, sum.summary.clone())
            })
            .collect();
        tokio::task::spawn_blocking(move || {
            pages
                .iter()
                .map(|(html, summary)| EntryCtx::content_text(html.as_deref(), summary.as_deref()))
                .collect::<Vec<String>>()
        })
        .await
        .map_err(ApiError::internal)?
    } else {
        Vec::new()
    }
    .into_iter();
    for sum in entries.iter_mut() {
        let detail = details.get(&sum.id);
        let (media_count, attachment_secs) = EntryCtx::media_stats(
            &sum.media,
            detail.map_or(&serde_json::Value::Null, |d| &d.attachments),
        );
        let ctx = EntryCtx {
            title: sum.title.clone().unwrap_or_default(),
            content: texts.next().unwrap_or_default(),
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

/// Applies the user's rewrites to one entry for the reader, and sets its
/// `open_mode` when a matching rule asks for full text or the website (only
/// for an entry with a link).
pub async fn rewrite_entry(s: &AppState, user_id: i64, entry: &mut Entry) -> ApiResult<()> {
    let rules = s.rules.get(&s.store, user_id).await?;
    let served = rules.served();
    if served.is_empty() {
        return Ok(());
    }
    let src = s
        .store
        .rule_sources_for_feed(entry.summary.feed_id, &[user_id])
        .await?
        .first()
        .map(source_ctx)
        .unwrap_or_else(|| orphan_source(entry.summary.feed_id, &entry.summary.feed_title));
    let ctx = entry_ctx(entry, served.iter().any(|r| r.conditions().needs_content()));
    let matched: Vec<&CompiledRule> = served
        .into_iter()
        .filter(|r| r.matches(&src, &ctx))
        .collect();
    entry.open_mode = open_mode(&matched, entry.summary.url.is_some());
    let rewriters: Vec<&CompiledRule> = matched.into_iter().filter(|r| r.has_rewrites()).collect();
    if !rewriters.is_empty() {
        let Entry {
            summary,
            content_html,
            content_full,
            ..
        } = entry;
        rewrite(
            rewriters.iter().copied(),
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
                rewriters,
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

/// How matching rules want the reader to open an entry: the website wins
/// over full text; neither applies without a link.
fn open_mode(matched: &[&CompiledRule], has_link: bool) -> Option<OpenMode> {
    let o = outcome(matched.iter().copied());
    match (has_link, o.open_website, o.full_text) {
        (false, ..) => None,
        (true, true, _) => Some(OpenMode::Website),
        (true, false, true) => Some(OpenMode::FullText),
        _ => None,
    }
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
    /// Checks the rule (compiling its patterns off the async threads).
    async fn into_input(self) -> ApiResult<RuleInput> {
        let RuleBody {
            name,
            enabled,
            trigger,
            scope,
            conditions,
            actions,
            sort_order,
            updated_at,
        } = self;
        let (name, conditions, actions) = off_async(move || {
            validate(&name, &conditions, &actions).map(|()| (name, conditions, actions))
        })
        .await
        .map_err(ApiError::internal)?
        .map_err(|e| ApiError::invalid(e.0))?;
        if sort_order.is_some_and(|o| !o.is_finite()) {
            return Err(ApiError::invalid("sort_order must be a number"));
        }
        let (scope_folder_id, scope_feed_id) = match scope {
            RuleScope::All => (None, None),
            RuleScope::Folder { id } => (Some(id), None),
            RuleScope::Feed { id } => (None, Some(id)),
        };
        Ok(RuleInput {
            name,
            enabled,
            sort_order,
            trigger: trigger.as_str().to_owned(),
            scope_folder_id,
            scope_feed_id,
            conditions: serde_json::to_value(&conditions).map_err(ApiError::internal)?,
            actions: serde_json::to_value(&actions).map_err(ApiError::internal)?,
            version: updated_at,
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

/// Conditions to count on your recent entries, for the editor's "matches
/// N of the last M" line. Nothing is saved or changed.
#[derive(Debug, Deserialize, ToSchema)]
pub struct RulePreview {
    /// Default: all subscriptions.
    #[serde(default)]
    pub scope: RuleScope,
    #[serde(default)]
    pub conditions: Conditions,
    /// How many of your newest entries in the scope to look at: 1 to 1,000
    /// (default 500).
    pub limit: Option<usize>,
}

/// An entry a preview matched.
#[derive(Debug, Serialize, ToSchema)]
pub struct PreviewSample {
    pub id: i64,
    pub title: Option<String>,
    pub feed_title: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RulePreviewResult {
    /// Entries looked at, newest first (fewer than asked when the scope has
    /// fewer).
    pub checked: usize,
    /// Of those, the ones the conditions match.
    pub matched: usize,
    /// The newest few matches.
    pub samples: Vec<PreviewSample>,
}

/// A rule as exported and imported: no id, version or order.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct PortableRule {
    pub name: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub trigger: RuleTrigger,
    /// Folder and feed scopes name ids in the exporting account: they import
    /// only into the same account.
    #[serde(default)]
    pub scope: RuleScope,
    #[serde(default)]
    pub conditions: Conditions,
    pub actions: Vec<Action>,
}

impl From<Rule> for PortableRule {
    fn from(r: Rule) -> Self {
        PortableRule {
            name: r.name,
            enabled: r.enabled,
            trigger: r.trigger,
            scope: r.scope,
            conditions: r.conditions,
            actions: r.actions,
        }
    }
}

/// Rules to import, as exported (`PortableRule`); other fields are ignored.
#[derive(Debug, Deserialize, ToSchema)]
pub struct RuleImport {
    /// At most 200. Each is checked on its own, so one bad rule is reported
    /// without hiding the others.
    #[schema(value_type = Vec<Object>)]
    pub rules: Vec<serde_json::Value>,
    /// Import the valid rules even when some aren't. By default nothing is
    /// imported unless every rule is valid.
    #[serde(default)]
    pub skip_invalid: bool,
}

/// Why one rule of an import was refused.
#[derive(Debug, Serialize, ToSchema)]
pub struct RuleImportError {
    /// Its position in `rules`, from 0.
    pub index: usize,
    /// Its name, when it has one.
    pub name: Option<String>,
    pub message: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RuleImportReport {
    /// The rules created, in order (empty when some were invalid and
    /// `skip_invalid` was off).
    pub created: Vec<Rule>,
    pub errors: Vec<RuleImportError>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RuleRun {
    /// Entries looked at (newest first, at most 5,000).
    pub checked: usize,
    /// Of those, the entries the rule matched (its actions applied to each,
    /// including ones already read, starred or saved).
    pub matched: usize,
}

// ── Hidden feeds ────────────────────────────────────────────────────────────

/// The hidden feeds and folders a session with them locked doesn't see: a
/// rule scoped to one is left out of its answers (404 by id), and naming
/// one as a scope fails as for a feed or folder that isn't yours. The rules
/// themselves keep running either way.
struct HiddenScopes {
    feeds: HashSet<i64>,
    folders: HashSet<i64>,
}

impl HiddenScopes {
    /// `None` when `include_hidden` (the session sees them).
    async fn load(s: &AppState, user_id: i64, include_hidden: bool) -> ApiResult<Option<Self>> {
        if include_hidden {
            return Ok(None);
        }
        Ok(Some(HiddenScopes {
            feeds: s.store.hidden_feed_ids(user_id).await?,
            folders: s.store.hidden_folder_ids(user_id).await?,
        }))
    }

    fn hides(&self, r: &lumen_store::Rule) -> bool {
        r.scope_feed_id.is_some_and(|id| self.feeds.contains(&id))
            || r.scope_folder_id
                .is_some_and(|id| self.folders.contains(&id))
    }

    /// The store's answer for a scope that isn't the user's.
    fn check(&self, input: &RuleInput) -> StoreResult<()> {
        if input
            .scope_folder_id
            .is_some_and(|id| self.folders.contains(&id))
        {
            return Err(StoreError::Invalid("unknown folder".into()));
        }
        if input
            .scope_feed_id
            .is_some_and(|id| self.feeds.contains(&id))
        {
            return Err(StoreError::Invalid("unknown feed".into()));
        }
        Ok(())
    }
}

/// The user's rules, without those scoped to a hidden feed or folder unless
/// `include_hidden`.
pub(crate) async fn visible_rules(
    s: &AppState,
    user_id: i64,
    include_hidden: bool,
) -> ApiResult<Vec<lumen_store::Rule>> {
    let mut rules = s.store.rules(user_id).await?;
    if let Some(hidden) = HiddenScopes::load(s, user_id, include_hidden).await? {
        rules.retain(|r| !hidden.hides(r));
    }
    Ok(rules)
}

/// One rule; 404 when it is scoped to a hidden feed or folder and the
/// session has them locked.
async fn visible_rule(s: &AppState, me: &CurrentUser, id: i64) -> ApiResult<lumen_store::Rule> {
    let rule = s.store.rule(me.id, id).await?;
    if HiddenScopes::load(s, me.id, me.hidden_unlocked)
        .await?
        .is_some_and(|hidden| hidden.hides(&rule))
    {
        return Err(ApiError::not_found());
    }
    Ok(rule)
}

/// Fails as for a scope that isn't yours when the session has hidden feeds
/// locked and the scope is one of them.
async fn check_scope_visible(s: &AppState, me: &CurrentUser, input: &RuleInput) -> ApiResult<()> {
    if let Some(hidden) = HiddenScopes::load(s, me.id, me.hidden_unlocked).await? {
        hidden.check(input)?;
    }
    Ok(())
}

// ── Handlers ────────────────────────────────────────────────────────────────

/// Your rules, in the order they run.
///
/// While hidden feeds are locked, rules scoped to a hidden feed or folder
/// are left out (they still run).
#[utoipa::path(get, path = "/api/v1/rules", tag = "rules",
    responses((status = 200, body = Vec<Rule>)))]
pub async fn list_rules(State(s): State<AppState>, me: CurrentUser) -> ApiResult<Json<Vec<Rule>>> {
    Ok(Json(
        visible_rules(&s, me.id, me.hidden_unlocked)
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
    Ok(Json(visible_rule(&s, &me, id).await?.into()))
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
    let input = body.into_input().await?;
    check_scope_visible(&s, &me, &input).await?;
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
    let input = body.into_input().await?;
    visible_rule(&s, &me, id).await?;
    check_scope_visible(&s, &me, &input).await?;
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
    visible_rule(&s, &me, id).await?;
    s.store.delete_rule(me.id, id).await?;
    s.rules.invalidate(me.id);
    Ok(StatusCode::NO_CONTENT)
}

/// Try conditions (and rewrites) on one entry without saving anything.
///
/// Counts against the same per-account limit as previews (60 a minute).
#[utoipa::path(post, path = "/api/v1/rules/test", tag = "rules", request_body = RuleTest,
    responses((status = 200, body = RuleTestResult), (status = 404, body = ErrorBody),
              (status = 422, body = ErrorBody), (status = 429, body = ErrorBody)))]
pub async fn test_rule(
    State(s): State<AppState>,
    me: CurrentUser,
    Json(body): Json<RuleTest>,
) -> ApiResult<Json<RuleTestResult>> {
    // Compiling is the costly part: counted first, valid or not.
    s.limits.take_rule_preview(me.id)?;
    let RuleTest {
        entry_id,
        scope,
        conditions,
        actions,
    } = body;
    let rule = off_async(move || CompiledRule::preview(0, scope, &conditions, actions))
        .await
        .map_err(ApiError::internal)?
        .map_err(|e| ApiError::invalid(e.0))?;
    // The preview shows the entry's text: a hidden feed's only while unlocked.
    ensure_entry_visible(&s, &me, entry_id).await?;
    let mut entry = s.store.entry(me.id, entry_id).await?;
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

/// Walks the user's newest `limit` visible entries in the rule's scope
/// (hidden feeds' as `hidden` says), newest first, calling `visit` with each and whether the rule matches.
/// Returns how many were looked at.
async fn scan_scope(
    s: &AppState,
    user_id: i64,
    hidden: lumen_store::HiddenFeeds,
    rule: &CompiledRule,
    limit: usize,
    mut visit: impl FnMut(&Entry, bool),
) -> ApiResult<usize> {
    let sources = user_sources(s, user_id).await?;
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
        hidden,
        ..Default::default()
    };
    let mut checked = 0;
    while checked < limit {
        scan.limit = SCAN_BATCH.min(i64::try_from(limit - checked).unwrap_or(SCAN_BATCH));
        let batch = s.store.scan_entries(user_id, &scan).await?;
        let Some(last) = batch.last() else { break };
        scan.before = Some((last.summary.sort_at, last.summary.id));
        let full = batch.len() as i64 == scan.limit;
        checked += batch.len();
        let (batch, ctxs) = batch_contexts(batch, scan.with_content).await?;
        for (e, ctx) in batch.iter().zip(&ctxs) {
            let src = source_for(&sources, &mut orphans, &e.summary);
            visit(e, rule.matches(src, ctx));
        }
        if !full {
            break;
        }
    }
    Ok(checked)
}

/// Count how many of your recent entries conditions match.
///
/// For the rule editor's "matches N of the last M entries" while you edit:
/// looks at your newest entries in the scope (500 by default, at most
/// 1,000), and returns the count and the newest few matches. Nothing is
/// saved. Limited to 60 previews a minute per account, with the one-entry
/// tests (`POST /api/v1/rules/test`); one that doesn't compile counts too.
#[utoipa::path(post, path = "/api/v1/rules/preview", tag = "rules", request_body = RulePreview,
    responses((status = 200, body = RulePreviewResult), (status = 422, body = ErrorBody),
              (status = 429, body = ErrorBody)))]
pub async fn preview_rule(
    State(s): State<AppState>,
    me: CurrentUser,
    Json(body): Json<RulePreview>,
) -> ApiResult<Json<RulePreviewResult>> {
    let limit = body.limit.unwrap_or(PREVIEW_DEFAULT);
    if !(1..=PREVIEW_MAX).contains(&limit) {
        return Err(ApiError::invalid(format!(
            "limit must be 1 to {PREVIEW_MAX}"
        )));
    }
    // Compiling is the costly part: counted first, valid or not.
    s.limits.take_rule_preview(me.id)?;
    let RulePreview {
        scope, conditions, ..
    } = body;
    let rule = off_async(move || CompiledRule::preview(0, scope, &conditions, Vec::new()))
        .await
        .map_err(ApiError::internal)?
        .map_err(|e| ApiError::invalid(e.0))?;
    let mut matched = 0;
    let mut samples = Vec::new();
    let checked = scan_scope(&s, me.id, me.hidden_listing(), &rule, limit, |e, hit| {
        if hit {
            matched += 1;
            if samples.len() < PREVIEW_SAMPLES {
                samples.push(PreviewSample {
                    id: e.summary.id,
                    title: e.summary.title.clone(),
                    feed_title: e.summary.feed_title.clone(),
                });
            }
        }
    })
    .await?;
    Ok(Json(RulePreviewResult {
        checked,
        matched,
        samples,
    }))
}

/// Your rules as a file to keep or share (`lumen-rules.json`): what
/// `POST /api/v1/rules/import` takes. Without the ones scoped to hidden
/// feeds or folders while they are locked.
#[utoipa::path(get, path = "/api/v1/rules/export", tag = "rules",
    responses((status = 200, body = Vec<PortableRule>)))]
pub async fn export_rules(State(s): State<AppState>, me: CurrentUser) -> ApiResult<Response> {
    let rules: Vec<PortableRule> = visible_rules(&s, me.id, me.hidden_unlocked)
        .await?
        .into_iter()
        .map(|r| Rule::from(r).into())
        .collect();
    let mut resp = Json(rules).into_response();
    resp.headers_mut().insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("attachment; filename=\"lumen-rules.json\""),
    );
    Ok(resp)
}

/// One imported rule, checked: parsed, valid, its scope one of yours (and
/// not `hidden`).
async fn check_import(
    s: &AppState,
    user_id: i64,
    hidden: Option<&HiddenScopes>,
    value: serde_json::Value,
) -> Result<RuleInput, String> {
    let rule: PortableRule =
        serde_json::from_value(value).map_err(|e| format!("this isn't a Lumen rule: {e}"))?;
    let body = RuleBody {
        name: rule.name,
        enabled: rule.enabled,
        trigger: rule.trigger,
        scope: rule.scope,
        conditions: rule.conditions,
        actions: rule.actions,
        sort_order: None,
        updated_at: None,
    };
    let input = body
        .into_input()
        .await
        .map_err(|e| e.message().to_owned())?;
    let scope = match (input.scope_folder_id, input.scope_feed_id) {
        (Some(folder), _) => s.store.check_folder(user_id, Some(folder)).await,
        (None, Some(feed)) => s.store.check_feed(user_id, Some(feed)).await,
        (None, None) => Ok(()),
    }
    .and_then(|()| hidden.map_or(Ok(()), |h| h.check(&input)));
    match scope {
        Ok(()) => Ok(input),
        Err(StoreError::Invalid(_)) => {
            Err("its folder or feed isn't in your library; choose another scope".into())
        }
        Err(e) => Err(ApiError::from(e).message().to_owned()),
    }
}

/// Import rules (as exported).
///
/// Every rule is checked first: shape, conditions, actions, a scope in your
/// library, the 200-rule limit. With a problem anywhere nothing is created
/// and each problem is listed, unless `skip_invalid` is set: then the valid
/// rules are created and the others listed. Imported rules run after yours.
#[utoipa::path(post, path = "/api/v1/rules/import", tag = "rules", request_body = RuleImport,
    responses((status = 200, body = RuleImportReport), (status = 422, body = ErrorBody)))]
pub async fn import_rules(
    State(s): State<AppState>,
    me: CurrentUser,
    Json(body): Json<RuleImport>,
) -> ApiResult<Json<RuleImportReport>> {
    if body.rules.is_empty() {
        return Err(ApiError::invalid("there are no rules to import"));
    }
    if body.rules.len() > IMPORT_MAX {
        return Err(ApiError::invalid(format!(
            "at most {IMPORT_MAX} rules at once"
        )));
    }
    let room = usize::try_from(MAX_RULES)
        .unwrap_or(0)
        .saturating_sub(s.store.rules(me.id).await?.len());
    let hidden = HiddenScopes::load(&s, me.id, me.hidden_unlocked).await?;
    let mut valid = Vec::new();
    let mut errors = Vec::new();
    for (index, value) in body.rules.into_iter().enumerate() {
        let name = value
            .get("name")
            .and_then(serde_json::Value::as_str)
            .map(|n| n.chars().take(200).collect::<String>());
        match check_import(&s, me.id, hidden.as_ref(), value).await {
            Ok(_) if valid.len() >= room => errors.push(RuleImportError {
                index,
                name,
                message: format!("an account can have at most {MAX_RULES} rules"),
            }),
            Ok(input) => valid.push((index, name, input)),
            Err(message) => errors.push(RuleImportError {
                index,
                name,
                message,
            }),
        }
    }
    let mut created = Vec::new();
    if errors.is_empty() || body.skip_invalid {
        for (index, name, input) in valid {
            match s.store.create_rule(me.id, &input).await {
                Ok(rule) => created.push(rule.into()),
                // Only a change made meanwhile (a folder deleted, the limit
                // reached on another device) gets here.
                Err(e) => errors.push(RuleImportError {
                    index,
                    name,
                    message: ApiError::from(e).message().to_owned(),
                }),
            }
        }
        errors.sort_by_key(|e| e.index);
    }
    if !created.is_empty() {
        s.rules.invalidate(me.id);
    }
    Ok(Json(RuleImportReport { created, errors }))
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
    let stored = visible_rule(&s, &me, id).await?;
    let rule = off_async(move || compile_stored(&stored))
        .await
        .map_err(ApiError::internal)?
        .map_err(|e| ApiError::invalid(e.0))?;
    if !rule.actions.iter().any(Action::is_state) {
        return Err(ApiError::invalid(
            "this rule has no read, star, read later or hide action to apply",
        ));
    }
    let o = outcome([&rule]);
    let mut effects = Vec::new();
    let checked = scan_scope(
        &s,
        me.id,
        me.hidden_listing(),
        &rule,
        RUN_LIMIT,
        |e, hit| {
            if hit {
                effects.push(RuleEffect {
                    entry_id: e.summary.id,
                    read: o.mark_read,
                    star: o.star,
                    read_later: o.read_later,
                    hide: o.hide,
                });
            }
        },
    )
    .await?;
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

/// What a user's rules do to a feed's new entries.
#[derive(Debug, Default)]
pub struct NewEntryActions {
    /// State changes to store.
    pub effects: Vec<RuleEffect>,
    /// Positions (in `entries`) to notify about.
    pub notify: Vec<usize>,
    /// Entry ids whose full text to fetch.
    pub full_text: Vec<i64>,
}

/// Evaluates new entries of a feed against `rules` for one user. `entries`
/// and `ctxs` are parallel.
pub fn evaluate_new(
    rules: &UserRules,
    src: &SourceCtx,
    entries: &[RuleEntry],
    ctxs: &[EntryCtx],
) -> NewEntryActions {
    let mut effects = Vec::new();
    let mut notify = Vec::new();
    let mut full_text = Vec::new();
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
        if o.full_text && e.url.is_some() {
            full_text.push(e.id);
        }
    }
    NewEntryActions {
        effects,
        notify,
        full_text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Compiling rules (regexes) never runs on the async worker that asked:
    /// on a single-threaded runtime it lands on another thread.
    #[tokio::test(flavor = "current_thread")]
    async fn rules_compile_off_the_async_threads() {
        let caller = std::thread::current().id();
        let (thread, compiled) = off_async(|| {
            let rule = CompiledRule::preview(
                0,
                RuleScope::All,
                &serde_json::from_value(serde_json::json!({
                    "any": [[{"field": "entry_title", "op": "regex", "value": r"\w{10}"}]]
                }))
                .unwrap(),
                Vec::new(),
            );
            (std::thread::current().id(), rule.is_ok())
        })
        .await
        .unwrap();
        assert_ne!(thread, caller);
        assert!(compiled);
    }

    #[tokio::test]
    #[should_panic(expected = "compiler bug")]
    async fn a_panic_while_compiling_is_passed_on() {
        let _ = off_async(|| panic!("compiler bug")).await;
    }
}
