//! Rules engine: compile rules once (regexes included), evaluate them against
//! entries at ingest, when you star something, or on demand, and apply the
//! results (state changes, rewrites, full text, notifications, webhooks).

use std::{collections::HashMap, sync::Arc};

use lumen_db::{
    Entry, Feed, NewEntry,
    rules::{EntryEffects, Rule, RuleInput, RuleTrigger},
};
use lumen_types::{
    Condition, Field, FieldKind, Op, Operation, RewriteTarget, RuleRunResult, RuleScope,
    RuleTestResult, ViewType, view_from_str,
};
use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};

use crate::{Engine, EngineError, EngineResult, Event, sanitize::html_to_text};

pub const WEBHOOK: &str = "webhook";
/// Entries a "run on existing entries" pass looks at, newest first.
const RUN_LIMIT: i64 = 5000;
/// Entries a rule test looks at.
const TEST_LIMIT: i64 = 500;

/// What a feed (or inbox) looks like to a rule.
#[derive(Debug, Clone, Default)]
pub struct SourceCtx {
    /// Whose feed or inbox this is.
    pub user_id: Option<i64>,
    pub feed_id: Option<i64>,
    pub title: String,
    pub feed_url: String,
    pub site_url: String,
    pub view: ViewType,
    /// The source's folder and all of its ancestors.
    pub folder_ids: Vec<i64>,
    pub folder_names: Vec<String>,
}

/// What an entry looks like to a rule.
#[derive(Debug, Clone, Default)]
pub struct EntryCtx {
    pub title: String,
    /// Plain text of the body (or description).
    pub content: String,
    pub url: String,
    pub author: String,
    pub media_count: usize,
    pub attachment_secs: u64,
    pub read: bool,
    pub starred: bool,
}

impl EntryCtx {
    pub fn from_new(e: &NewEntry) -> Self {
        let body = e
            .content_html
            .as_deref()
            .or(e.description.as_deref())
            .unwrap_or("");
        EntryCtx {
            title: e.title.clone().unwrap_or_default(),
            content: html_to_text(body),
            url: e.url.clone().unwrap_or_default(),
            author: e.author.clone().unwrap_or_default(),
            media_count: e.media.len(),
            attachment_secs: e
                .attachments
                .iter()
                .filter_map(|a| a.duration_secs)
                .max()
                .unwrap_or(0),
            read: false,
            starred: false,
        }
    }

    pub fn from_entry(e: &Entry) -> Self {
        let body = e
            .content_html
            .as_deref()
            .or(e.content_readable.as_deref())
            .or(e.description.as_deref())
            .unwrap_or("");
        EntryCtx {
            title: e.title.clone().unwrap_or_default(),
            content: html_to_text(body),
            url: e.url.clone().unwrap_or_default(),
            author: e.author.clone().unwrap_or_default(),
            media_count: e.media.len(),
            attachment_secs: e
                .attachments
                .iter()
                .filter_map(|a| a.duration_secs)
                .max()
                .unwrap_or(0),
            read: e.read_at.is_some(),
            starred: e.starred_at.is_some(),
        }
    }
}

enum Matcher {
    Text(String),
    Number(f64),
    View(ViewType),
    Status(String),
    Regex(Regex),
}

struct CompiledCondition {
    field: Field,
    op: Op,
    m: Matcher,
}

struct CompiledRewrite {
    from: Result<Regex, String>,
    to: String,
    target: RewriteTarget,
}

pub struct CompiledRule {
    pub rule: Rule,
    groups: Vec<Vec<CompiledCondition>>,
    rewrites: Vec<CompiledRewrite>,
}

fn compile_condition(c: &Condition) -> Result<CompiledCondition, String> {
    if !c.field.ops().contains(&c.op) {
        return Err(format!(
            "“{}” can't be used with {}",
            c.op.label(),
            c.field.label()
        ));
    }
    let m = match (c.field.kind(), c.op) {
        (FieldKind::Text, Op::Regex) => Matcher::Regex(
            Regex::new(&c.value).map_err(|e| format!("invalid regex “{}”: {e}", c.value))?,
        ),
        (FieldKind::Text, _) => Matcher::Text(c.value.trim().to_lowercase()),
        (FieldKind::Number, _) => Matcher::Number(
            c.value
                .trim()
                .parse()
                .map_err(|_| format!("{} needs a number", c.field.label()))?,
        ),
        (FieldKind::View, _) => Matcher::View(
            view_from_str(c.value.trim()).ok_or_else(|| format!("unknown view “{}”", c.value))?,
        ),
        (FieldKind::Status, _) => match c.value.trim() {
            v @ ("read" | "starred" | "unread" | "unstarred") => Matcher::Status(v.into()),
            v => return Err(format!("unknown status “{v}”")),
        },
    };
    Ok(CompiledCondition {
        field: c.field,
        op: c.op,
        m,
    })
}

fn text_matches(op: Op, m: &Matcher, haystacks: &[&str]) -> bool {
    match (op, m) {
        (Op::Regex, Matcher::Regex(r)) => haystacks.iter().any(|h| r.is_match(h)),
        (Op::Contains, Matcher::Text(t)) => haystacks.iter().any(|h| h.to_lowercase().contains(t)),
        (Op::NotContains, Matcher::Text(t)) => {
            !haystacks.iter().any(|h| h.to_lowercase().contains(t))
        }
        (Op::Eq, Matcher::Text(t)) => haystacks.iter().any(|h| h.trim().to_lowercase() == *t),
        (Op::NotEq, Matcher::Text(t)) => !haystacks.iter().any(|h| h.trim().to_lowercase() == *t),
        _ => false,
    }
}

impl CompiledCondition {
    fn matches(&self, s: &SourceCtx, e: &EntryCtx) -> bool {
        let text = |h: &[&str]| text_matches(self.op, &self.m, h);
        match self.field {
            Field::EntryTitle => text(&[&e.title]),
            Field::EntryContent => text(&[&e.content]),
            Field::EntryUrl => text(&[&e.url]),
            Field::EntryAuthor => text(&[&e.author]),
            Field::FeedTitle => text(&[&s.title]),
            Field::FeedUrl => text(&[&s.feed_url]),
            Field::SiteUrl => text(&[&s.site_url]),
            Field::Folder => {
                let names: Vec<&str> = s.folder_names.iter().map(String::as_str).collect();
                text(&names)
            }
            Field::View => match &self.m {
                Matcher::View(v) => (s.view == *v) == (self.op == Op::Eq),
                _ => false,
            },
            Field::Status => match &self.m {
                Matcher::Status(st) => match st.as_str() {
                    "read" => e.read,
                    "unread" => !e.read,
                    "starred" => e.starred,
                    _ => !e.starred,
                },
                _ => false,
            },
            Field::MediaCount | Field::AttachmentDuration => {
                let v = if self.field == Field::MediaCount {
                    e.media_count as f64
                } else {
                    e.attachment_secs as f64
                };
                match (&self.m, self.op) {
                    (Matcher::Number(n), Op::Eq) => (v - n).abs() < f64::EPSILON,
                    (Matcher::Number(n), Op::NotEq) => (v - n).abs() >= f64::EPSILON,
                    (Matcher::Number(n), Op::Gt) => v > *n,
                    (Matcher::Number(n), Op::Lt) => v < *n,
                    _ => false,
                }
            }
        }
    }
}

impl CompiledRule {
    pub fn compile(rule: Rule) -> Result<Self, String> {
        let groups = rule
            .conditions
            .any
            .iter()
            .map(|g| {
                g.iter()
                    .map(compile_condition)
                    .collect::<Result<Vec<_>, _>>()
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut rewrites = vec![];
        for op in &rule.operations {
            if let Operation::Rewrite { rules } = op {
                for r in rules.iter().filter(|r| !r.from.is_empty()) {
                    let from = if r.regex {
                        Regex::new(&r.from).map_err(|e| format!("invalid regex “{}”: {e}", r.from))
                    } else {
                        RegexBuilder::new(&regex::escape(&r.from))
                            .case_insensitive(true)
                            .build()
                            .map_err(|e| e.to_string())
                    };
                    from.as_ref().map_err(Clone::clone)?;
                    // Literal replacements must not expand `$1`.
                    let to = if r.regex {
                        r.to.clone()
                    } else {
                        r.to.replace('$', "$$")
                    };
                    rewrites.push(CompiledRewrite {
                        from,
                        to,
                        target: r.target,
                    });
                }
            }
            if let Operation::Webhook { urls } = op {
                for u in urls {
                    let ok = url::Url::parse(u)
                        .map(|p| matches!(p.scheme(), "http" | "https"))
                        .unwrap_or(false);
                    if !ok {
                        return Err(format!("webhook “{u}” must be an http(s) URL"));
                    }
                }
            }
        }
        Ok(CompiledRule {
            rule,
            groups,
            rewrites,
        })
    }

    pub fn in_scope(&self, s: &SourceCtx) -> bool {
        match self.rule.scope {
            RuleScope::All => true,
            RuleScope::Folder { id } => s.folder_ids.contains(&id),
        }
    }

    pub fn matches(&self, s: &SourceCtx, e: &EntryCtx) -> bool {
        self.in_scope(s)
            && (self.groups.is_empty()
                || self
                    .groups
                    .iter()
                    .any(|g| g.iter().all(|c| c.matches(s, e))))
    }

    /// Apply this rule's rewrites to an incoming entry.
    pub fn rewrite(&self, e: &mut NewEntry) {
        for rw in &self.rewrites {
            let Ok(re) = &rw.from else { continue };
            let apply = |s: &mut Option<String>| {
                if let Some(v) = s.as_mut() {
                    let out = re.replace_all(v, rw.to.as_str());
                    if let std::borrow::Cow::Owned(o) = out {
                        *v = o;
                    }
                }
            };
            if matches!(rw.target, RewriteTarget::All | RewriteTarget::Title) {
                apply(&mut e.title);
            }
            if matches!(rw.target, RewriteTarget::All | RewriteTarget::Content) {
                apply(&mut e.description);
                apply(&mut e.content_html);
            }
        }
        // A rewrite can produce any markup (e.g. from an imported rule):
        // clean it again like feed HTML.
        if self
            .rewrites
            .iter()
            .any(|rw| matches!(rw.target, RewriteTarget::All | RewriteTarget::Content))
            && let Some(h) = e.content_html.as_mut()
        {
            *h = crate::sanitize::sanitize_html(h, None);
        }
    }
}

/// Check a rule before saving it (regexes, numbers, webhook URLs).
pub fn validate(r: &RuleInput) -> Result<(), String> {
    if r.name.trim().is_empty() {
        return Err("give the rule a name".into());
    }
    if r.operations.is_empty() {
        return Err("choose at least one thing for the rule to do".into());
    }
    CompiledRule::compile(Rule {
        id: 0,
        name: r.name.clone(),
        enabled: r.enabled,
        sort_order: 0.0,
        trigger: r.trigger,
        scope: r.scope.clone(),
        conditions: r.conditions.clone(),
        operations: r.operations.clone(),
        created_at: 0,
        updated_at: 0,
    })
    .map(|_| ())
}

/// Everything a set of matching rules asks for, for one entry.
#[derive(Debug, Default)]
pub struct Outcome {
    pub effects: EntryEffects,
    pub full_text: bool,
    pub notify: bool,
    pub webhooks: Vec<String>,
    pub summarize: bool,
    /// Target language (empty = the AI output language).
    pub translate: Option<String>,
    pub rule_names: Vec<String>,
}

pub fn outcome<'a>(rules: impl Iterator<Item = &'a CompiledRule>) -> Outcome {
    let mut o = Outcome::default();
    for r in rules {
        o.rule_names.push(r.rule.name.clone());
        for op in &r.rule.operations {
            match op {
                Operation::FullText => {
                    o.full_text = true;
                    o.effects.open_mode = Some("full_text".into());
                }
                Operation::SourceContent => o.effects.open_mode = Some("website".into()),
                Operation::Notify => o.notify = true,
                Operation::MarkRead => o.effects.mark_read = true,
                Operation::Block => o.effects.hide = true,
                Operation::Star => o.effects.star = true,
                Operation::ReadLater => o.effects.read_later = true,
                Operation::Rewrite { .. } => {}
                Operation::Webhook { urls } => {
                    for u in urls {
                        if !o.webhooks.contains(u) {
                            o.webhooks.push(u.clone());
                        }
                    }
                }
                Operation::Summarize => o.summarize = true,
                Operation::Translate { language } => {
                    o.translate = Some(language.trim().to_string())
                }
            }
        }
    }
    o
}

/// Enabled rules for one trigger, compiled. Broken rules are skipped (and
/// logged): they can only get in by editing the database directly.
pub struct RuleSet {
    pub rules: Vec<CompiledRule>,
}

impl RuleSet {
    pub fn matching<'a>(
        &'a self,
        s: &'a SourceCtx,
        e: &'a EntryCtx,
    ) -> impl Iterator<Item = &'a CompiledRule> + 'a {
        self.rules.iter().filter(move |r| r.matches(s, e))
    }
}

/// What applying rules to a batch of entries asked for.
#[derive(Debug, Default)]
pub(crate) struct Applied {
    /// Entries to fetch the full article for.
    pub full_text: Vec<i64>,
    /// Entries a rule hid.
    pub hidden: Vec<i64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct WebhookJob {
    pub url: String,
    pub body: serde_json::Value,
}

/// (entry id, language) pairs to queue for an AI job.
type AiJobs = Vec<(i64, String)>;

impl Engine {
    /// Compiled, enabled rules for a trigger (cached until rules change).
    pub async fn rule_set(&self, uid: i64, trigger: RuleTrigger) -> EngineResult<Arc<RuleSet>> {
        if let Some(set) = self.0.rule_cache.lock().unwrap().get(&(uid, trigger)) {
            return Ok(set.clone());
        }
        let rules = self.db().rules(uid).await?;
        let compiled = rules
            .into_iter()
            .filter(|r| r.enabled && r.trigger == trigger)
            .filter_map(|r| {
                let name = r.name.clone();
                CompiledRule::compile(r)
                    .inspect_err(
                        |e| tracing::warn!(rule = %name, error = %e, "skipping invalid rule"),
                    )
                    .ok()
            })
            .collect();
        let set = Arc::new(RuleSet { rules: compiled });
        self.0
            .rule_cache
            .lock()
            .unwrap()
            .insert((uid, trigger), set.clone());
        Ok(set)
    }

    fn invalidate_rules(&self) {
        self.0.rule_cache.lock().unwrap().clear();
    }

    pub async fn create_rule(&self, uid: i64, r: &RuleInput) -> EngineResult<Rule> {
        validate(r).map_err(EngineError::Invalid)?;
        let rule = self.db().create_rule(uid, r).await?;
        self.invalidate_rules();
        Ok(rule)
    }

    pub async fn update_rule(&self, uid: i64, id: i64, r: &RuleInput) -> EngineResult<Rule> {
        validate(r).map_err(EngineError::Invalid)?;
        self.db().owns("actions", id, uid).await?;
        let rule = self.db().update_rule(id, r).await?;
        self.invalidate_rules();
        Ok(rule)
    }

    pub async fn delete_rule(&self, uid: i64, id: i64) -> EngineResult<()> {
        self.db().owns("actions", id, uid).await?;
        self.db().delete_rule(id).await?;
        self.invalidate_rules();
        Ok(())
    }

    /// Import rules (appended after the existing ones). Returns how many.
    pub async fn import_rules(&self, uid: i64, rules: &[RuleInput]) -> EngineResult<usize> {
        for (i, r) in rules.iter().enumerate() {
            validate(r)
                .map_err(|e| EngineError::Invalid(format!("rule {} (“{}”): {e}", i + 1, r.name)))?;
        }
        for r in rules {
            let mut r = r.clone();
            r.sort_order = None;
            r.updated_at = None;
            self.db().create_rule(uid, &r).await?;
        }
        self.invalidate_rules();
        Ok(rules.len())
    }

    /// Folder chain (the folder and its ancestors) for scope and conditions.
    async fn folder_chain(&self, folder_id: Option<i64>) -> EngineResult<(Vec<i64>, Vec<String>)> {
        let (mut ids, mut names) = (vec![], vec![]);
        let mut cur = folder_id;
        while let Some(id) = cur {
            if ids.contains(&id) || ids.len() > 64 {
                break;
            }
            let Ok(f) = self.db().folder(id).await else {
                break;
            };
            ids.push(f.id);
            names.push(f.name.clone());
            cur = f.parent_id;
        }
        Ok((ids, names))
    }

    pub async fn feed_ctx(&self, feed: &Feed) -> EngineResult<SourceCtx> {
        let (folder_ids, folder_names) = self.folder_chain(feed.folder_id).await?;
        Ok(SourceCtx {
            user_id: self.db().owner_of("feeds", feed.id).await?,
            feed_id: Some(feed.id),
            title: feed.display_title().to_string(),
            feed_url: feed.url.clone(),
            site_url: feed.site_url.clone().unwrap_or_default(),
            view: feed.view_type,
            folder_ids,
            folder_names,
        })
    }

    /// Context for an entry's source, cached per feed in `cache`.
    pub(crate) async fn source_for(
        &self,
        e: &Entry,
        cache: &mut HashMap<Option<i64>, SourceCtx>,
    ) -> EngineResult<SourceCtx> {
        if let Some(s) = cache.get(&e.feed_id) {
            return Ok(s.clone());
        }
        let ctx = match e.feed_id {
            Some(id) => match self.db().feed(id).await {
                Ok(f) => self.feed_ctx(&f).await?,
                Err(_) => SourceCtx::default(),
            },
            None => SourceCtx::default(),
        };
        cache.insert(e.feed_id, ctx.clone());
        Ok(ctx)
    }

    /// Apply new-entry rewrites to incoming entries (before they are stored).
    pub(crate) async fn rewrite_incoming(
        &self,
        src: &SourceCtx,
        entries: &mut [NewEntry],
    ) -> EngineResult<()> {
        let Some(uid) = src.user_id else {
            return Ok(());
        };
        let set = self.rule_set(uid, RuleTrigger::NewEntry).await?;
        if !set.rules.iter().any(|r| !r.rewrites.is_empty()) {
            return Ok(());
        }
        for e in entries.iter_mut() {
            let ctx = EntryCtx::from_new(e);
            let matched: Vec<&CompiledRule> = set.matching(src, &ctx).collect();
            for r in matched {
                r.rewrite(e);
            }
        }
        Ok(())
    }

    /// Run the rules of `trigger` over stored entries and apply the results.
    pub(crate) async fn apply_rules(
        &self,
        trigger: RuleTrigger,
        entry_ids: &[i64],
        src: Option<&SourceCtx>,
    ) -> EngineResult<Applied> {
        if entry_ids.is_empty() {
            return Ok(Applied::default());
        }
        let mut sets: HashMap<i64, Arc<RuleSet>> = HashMap::new();
        let mut cache = HashMap::new();
        let mut effects = vec![];
        let mut full_text = vec![];
        // Per owner: entries to summarize and translate, and whether unread
        // counts changed.
        let mut ai: HashMap<i64, (AiJobs, AiJobs)> = HashMap::new();
        let mut changed: Vec<i64> = vec![];
        for id in entry_ids {
            let owner = match src.and_then(|s| s.user_id) {
                Some(u) => u,
                None => match self.db().owner_of("entries", *id).await? {
                    Some(u) => u,
                    None => continue,
                },
            };
            let set = match sets.get(&owner) {
                Some(s) => s.clone(),
                None => {
                    let s = self.rule_set(owner, trigger).await?;
                    sets.insert(owner, s.clone());
                    s
                }
            };
            if set.rules.is_empty() {
                continue;
            }
            let Ok(entry) = self.db().entry(*id).await else {
                continue;
            };
            let s = match src {
                Some(s) => s.clone(),
                None => self.source_for(&entry, &mut cache).await?,
            };
            let ctx = EntryCtx::from_entry(&entry);
            let o = outcome(set.matching(&s, &ctx));
            if o.rule_names.is_empty() {
                continue;
            }
            if !o.effects.is_empty() {
                if (o.effects.mark_read || o.effects.hide) && !changed.contains(&owner) {
                    changed.push(owner);
                }
                effects.push((entry.id, o.effects.clone()));
            }
            if o.full_text {
                full_text.push(entry.id);
            }
            if o.notify && !o.effects.hide {
                self.notify_entry(owner, &entry, &s).await?;
            }
            for url in &o.webhooks {
                self.enqueue_webhook(url, &entry, &s).await?;
            }
            if o.summarize && !o.effects.hide {
                ai.entry(owner)
                    .or_default()
                    .0
                    .push((entry.id, String::new()));
            }
            if let Some(l) = o.translate.filter(|_| !o.effects.hide) {
                ai.entry(owner).or_default().1.push((entry.id, l));
            }
        }
        self.db().apply_rule_effects(&effects).await?;
        for (owner, (summarize, translate)) in ai {
            self.enqueue_ai(Some(owner), crate::ai::reading::SUMMARY_JOB, &summarize)
                .await?;
            self.enqueue_ai(Some(owner), crate::ai::reading::TRANSLATE_JOB, &translate)
                .await?;
        }
        for owner in changed {
            self.emit_to(Some(owner), Event::UnreadChanged);
        }
        let hidden = effects
            .iter()
            .filter(|(_, e)| e.hide)
            .map(|(id, _)| *id)
            .collect();
        Ok(Applied { full_text, hidden })
    }

    /// Rules with the "when starred" trigger.
    pub async fn on_starred(&self, uid: i64, entry_ids: &[i64]) -> EngineResult<()> {
        // Only `uid`'s entries: nobody may trigger another user's rules.
        let ids = self.db().owned_ids("entries", entry_ids, uid).await?;
        let applied = self.apply_rules(RuleTrigger::Starred, &ids, None).await?;
        self.enqueue_full_text(&applied.full_text).await
    }

    async fn notify_entry(&self, uid: i64, e: &Entry, s: &SourceCtx) -> EngineResult<()> {
        let title = e.title.clone().unwrap_or_else(|| "New entry".into());
        let body = (!s.title.is_empty()).then(|| s.title.clone());
        let n = self
            .db()
            .add_notification(Some(uid), Some(e.id), &title, body.as_deref())
            .await?;
        self.emit_to(
            Some(uid),
            Event::Notification {
                id: n.id,
                entry_id: n.entry_id,
                title: n.title.clone(),
                body: n.body.clone(),
            },
        );
        self.dispatch_notification(Some(uid), &n).await;
        Ok(())
    }

    async fn enqueue_webhook(&self, url: &str, e: &Entry, s: &SourceCtx) -> EngineResult<()> {
        let feed = match s.feed_id {
            Some(id) => self
                .db()
                .feed(id)
                .await
                .ok()
                .map(|f| serde_json::to_value(f).unwrap_or_default()),
            None => None,
        };
        let body = serde_json::json!({
            "entry": e,
            "feed": feed,
            "view": s.view.as_i64(),
        });
        self.db()
            .enqueue_job(
                WEBHOOK,
                Some(&format!("{}:{url}", e.id)),
                &WebhookJob {
                    url: url.to_string(),
                    body,
                },
                lumen_db::now_ms(),
            )
            .await?;
        self.0.jobs_wake.notify_one();
        Ok(())
    }

    pub(crate) async fn send_webhook(&self, job: &WebhookJob) -> EngineResult<()> {
        let (_, client) = self.media_client().await?;
        let resp = client
            .post(&job.url)
            .timeout(std::time::Duration::from_secs(15))
            .json(&job.body)
            .send()
            .await
            .map_err(|e| EngineError::Invalid(format!("webhook failed: {e}")))?;
        if !resp.status().is_success() {
            return Err(EngineError::Invalid(format!(
                "webhook answered {}",
                resp.status()
            )));
        }
        Ok(())
    }

    /// Which recent entries a (possibly unsaved) rule would match.
    pub async fn test_rule(&self, uid: i64, r: &RuleInput) -> EngineResult<RuleTestResult> {
        validate(r).map_err(EngineError::Invalid)?;
        let rule = CompiledRule::compile(rule_from_input(r)).map_err(EngineError::Invalid)?;
        let entries = self.db().latest_entries(uid, TEST_LIMIT).await?;
        let mut cache = HashMap::new();
        let (mut matched, mut samples) = (0, vec![]);
        for e in &entries {
            let s = self.source_for(e, &mut cache).await?;
            if rule.matches(&s, &EntryCtx::from_entry(e)) {
                matched += 1;
                if samples.len() < 20 {
                    samples.push((e.id, e.title.clone().unwrap_or_else(|| "Untitled".into())));
                }
            }
        }
        Ok(RuleTestResult {
            checked: entries.len(),
            matched,
            samples,
        })
    }

    /// Apply a saved rule's state changes (read, star, read later, hide,
    /// open mode, full text) to existing entries. Notifications, webhooks and
    /// rewrites only happen for new entries.
    pub async fn run_rule(&self, uid: i64, id: i64) -> EngineResult<RuleRunResult> {
        self.db().owns("actions", id, uid).await?;
        let rule =
            CompiledRule::compile(self.db().rule(id).await?).map_err(EngineError::Invalid)?;
        let entries = self.db().latest_entries(uid, RUN_LIMIT).await?;
        let mut cache = HashMap::new();
        let (mut effects, mut full_text) = (vec![], vec![]);
        for e in &entries {
            let s = self.source_for(e, &mut cache).await?;
            if !rule.matches(&s, &EntryCtx::from_entry(e)) {
                continue;
            }
            let o = outcome(std::iter::once(&rule));
            effects.push((e.id, o.effects));
            if o.full_text && e.content_readable.is_none() {
                full_text.push(e.id);
            }
        }
        let matched = effects.len();
        self.db().apply_rule_effects(&effects).await?;
        full_text.truncate(200);
        self.enqueue_full_text(&full_text).await?;
        self.emit_to(Some(uid), Event::UnreadChanged);
        Ok(RuleRunResult {
            checked: entries.len(),
            matched,
        })
    }
}

fn rule_from_input(r: &RuleInput) -> Rule {
    Rule {
        id: 0,
        name: r.name.clone(),
        enabled: true,
        sort_order: 0.0,
        trigger: r.trigger,
        scope: r.scope.clone(),
        conditions: r.conditions.clone(),
        operations: r.operations.clone(),
        created_at: 0,
        updated_at: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumen_types::{Conditions, Rewrite};

    fn rule(conds: Vec<Vec<Condition>>, ops: Vec<Operation>) -> CompiledRule {
        CompiledRule::compile(rule_from_input(&RuleInput {
            name: "t".into(),
            enabled: true,
            conditions: Conditions { any: conds },
            operations: ops,
            ..Default::default()
        }))
        .unwrap()
    }

    fn c(field: Field, op: Op, value: &str) -> Condition {
        Condition {
            field,
            op,
            value: value.into(),
        }
    }

    fn src() -> SourceCtx {
        SourceCtx {
            user_id: Some(1),
            feed_id: Some(1),
            title: "Rust Blog".into(),
            feed_url: "https://blog.rust-lang.org/feed.xml".into(),
            site_url: "https://blog.rust-lang.org/".into(),
            view: ViewType::Articles,
            folder_ids: vec![7, 3],
            folder_names: vec!["Rust".into(), "Tech".into()],
        }
    }

    fn entry(title: &str) -> EntryCtx {
        EntryCtx {
            title: title.into(),
            content: "about async".into(),
            media_count: 2,
            attachment_secs: 120,
            ..Default::default()
        }
    }

    #[test]
    fn or_of_and_groups() {
        let r = rule(
            vec![
                vec![
                    c(Field::EntryTitle, Op::Contains, "release"),
                    c(Field::Folder, Op::Eq, "tech"),
                ],
                vec![
                    c(Field::EntryContent, Op::Regex, r"\basync\b"),
                    c(Field::MediaCount, Op::Gt, "5"),
                ],
            ],
            vec![Operation::Star],
        );
        assert!(r.matches(&src(), &entry("Rust 1.90 Release")));
        assert!(!r.matches(&src(), &entry("Weekly news")));
        // Empty conditions match everything; scope still applies.
        let mut all = rule(vec![], vec![Operation::MarkRead]);
        assert!(all.matches(&src(), &entry("x")));
        all.rule.scope = RuleScope::Folder { id: 99 };
        assert!(!all.matches(&src(), &entry("x")));
        all.rule.scope = RuleScope::Folder { id: 3 };
        assert!(all.matches(&src(), &entry("x")), "ancestor folders count");
    }

    #[test]
    fn typed_fields() {
        let s = src();
        let e = entry("x");
        assert!(
            rule(
                vec![vec![c(Field::View, Op::Eq, "articles")]],
                vec![Operation::Star]
            )
            .matches(&s, &e)
        );
        assert!(
            rule(
                vec![vec![c(Field::View, Op::NotEq, "videos")]],
                vec![Operation::Star]
            )
            .matches(&s, &e)
        );
        assert!(
            rule(
                vec![vec![c(Field::AttachmentDuration, Op::Lt, "300")]],
                vec![Operation::Star]
            )
            .matches(&s, &e)
        );
        assert!(
            rule(
                vec![vec![c(Field::Status, Op::Eq, "unread")]],
                vec![Operation::Star]
            )
            .matches(&s, &e)
        );
        assert!(
            !rule(
                vec![vec![c(Field::Status, Op::Eq, "starred")]],
                vec![Operation::Star]
            )
            .matches(&s, &e)
        );
        assert!(
            rule(
                vec![vec![c(Field::FeedTitle, Op::NotContains, "python")]],
                vec![Operation::Star]
            )
            .matches(&s, &e)
        );
    }

    #[test]
    fn validation_catches_mistakes() {
        let base = |conds, ops| RuleInput {
            name: "x".into(),
            enabled: true,
            conditions: Conditions { any: conds },
            operations: ops,
            ..Default::default()
        };
        assert!(
            validate(&base(
                vec![vec![c(Field::EntryTitle, Op::Regex, "(")]],
                vec![Operation::Star]
            ))
            .is_err()
        );
        assert!(
            validate(&base(
                vec![vec![c(Field::MediaCount, Op::Gt, "many")]],
                vec![Operation::Star]
            ))
            .is_err()
        );
        assert!(
            validate(&base(
                vec![vec![c(Field::View, Op::Gt, "articles")]],
                vec![Operation::Star]
            ))
            .is_err()
        );
        assert!(validate(&base(vec![], vec![])).is_err());
        assert!(
            validate(&base(
                vec![],
                vec![Operation::Webhook {
                    urls: vec!["ftp://x".into()]
                }]
            ))
            .is_err()
        );
        assert!(
            validate(&base(
                vec![],
                vec![Operation::Webhook {
                    urls: vec!["https://hooks.test/x".into()]
                }]
            ))
            .is_ok()
        );
    }

    #[test]
    fn rewrites_literal_and_regex() {
        let r = rule(
            vec![],
            vec![Operation::Rewrite {
                rules: vec![
                    Rewrite {
                        from: "[Sponsored]".into(),
                        to: "".into(),
                        regex: false,
                        target: RewriteTarget::Title,
                    },
                    Rewrite {
                        from: r"utm_\w+=\w+&?".into(),
                        to: "".into(),
                        regex: true,
                        target: RewriteTarget::Content,
                    },
                    Rewrite {
                        from: "cost".into(),
                        to: "$5".into(),
                        regex: false,
                        target: RewriteTarget::All,
                    },
                ],
            }],
        );
        let mut e = NewEntry {
            title: Some("[sponsored] Great cost".into()),
            content_html: Some(r#"<a href="https://x.test/?utm_source=rss&id=1">x</a>"#.into()),
            ..Default::default()
        };
        r.rewrite(&mut e);
        assert_eq!(e.title.as_deref(), Some(" Great $5"));
        assert_eq!(
            e.content_html.as_deref(),
            Some(r#"<a href="https://x.test/?id=1" rel="noopener noreferrer nofollow">x</a>"#)
        );
        // Rewritten markup is cleaned again.
        let mut bad = NewEntry {
            content_html: Some(
                r#"<p>cost</p><script>alert(1)</script><iframe src="https://evil.test"></iframe>"#
                    .into(),
            ),
            ..Default::default()
        };
        r.rewrite(&mut bad);
        let html = bad.content_html.unwrap();
        assert!(
            !html.contains("<script") && !html.contains("evil.test"),
            "{html}"
        );
    }

    #[test]
    fn outcome_merges_operations() {
        let a = rule(
            vec![],
            vec![
                Operation::MarkRead,
                Operation::Webhook {
                    urls: vec!["https://a.test".into()],
                },
            ],
        );
        let b = rule(
            vec![],
            vec![
                Operation::SourceContent,
                Operation::Notify,
                Operation::Webhook {
                    urls: vec!["https://a.test".into()],
                },
            ],
        );
        let o = outcome([&a, &b].into_iter());
        assert!(o.effects.mark_read && o.notify);
        assert_eq!(o.effects.open_mode.as_deref(), Some("website"));
        assert_eq!(o.webhooks.len(), 1);
    }
}
