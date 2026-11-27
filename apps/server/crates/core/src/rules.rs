//! Rules (automatic actions) and the conditions smart folders share with them.
//!
//! A rule belongs to one user. Its *scope* picks which of that user's
//! subscriptions it looks at (all, a folder subtree, or one feed); its
//! *conditions* are an OR of AND groups over fields of the entry and its feed;
//! its *actions* say what to do with a matching entry.
//!
//! This module is pure: it compiles rules once (regexes included), evaluates
//! them against an [`EntryCtx`] and a [`SourceCtx`] the caller builds, and
//! applies rewrites to text. Loading rules, storing state changes and sending
//! notifications belong to the callers (`lumen-api`, the refresh worker).
//!
//! Regexes use the `regex` crate, which matches in linear time, so a pattern
//! can't be made to backtrack forever; compiled size is capped as well.
//!
//! Rewrites never change the shared, stored entry: they are applied when an
//! entry is served to the rule's owner. They are therefore not searchable, and
//! conditions always see the original text.

use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};

use crate::{
    sanitize::{html_to_text, sanitize_html},
    view::ViewType,
};

/// Longest rule or smart folder name, in characters.
pub const MAX_NAME_CHARS: usize = 200;
/// Most condition groups (OR) in one rule.
pub const MAX_GROUPS: usize = 20;
/// Most conditions in one rule, across all groups.
pub const MAX_CONDITIONS: usize = 50;
/// Longest condition value, rewrite pattern or replacement, in characters.
pub const MAX_VALUE_CHARS: usize = 1000;
/// Most actions in one rule.
pub const MAX_ACTIONS: usize = 20;
/// Compiled size limit for one regex (bytes of program and of lazy DFA).
const REGEX_SIZE_LIMIT: usize = 1 << 20;
/// A rewrite whose output would grow past this many bytes beyond twice the
/// input is skipped (a `$0$0$0…` replacement can't blow up memory).
const REWRITE_SLACK: usize = 64 * 1024;
/// Hard ceilings for a field after all of a user's rewrites, whatever its
/// original size (a chain of rewrites must not grow text without bound).
const MAX_REWRITTEN_TITLE: usize = 8 * 1024;
const MAX_REWRITTEN_SUMMARY: usize = 64 * 1024;
const MAX_REWRITTEN_HTML: usize = 4 * 1024 * 1024;

/// The most a field may grow to through a whole chain of rewrites: twice
/// its original size plus [`REWRITE_SLACK`], and never past `ceiling`.
fn rewrite_budget(original: Option<&str>, ceiling: usize) -> usize {
    original
        .map_or(0, str::len)
        .saturating_mul(2)
        .saturating_add(REWRITE_SLACK)
        .min(ceiling)
}

/// An invalid rule or smart folder, with a message for the person editing it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct InvalidRule(pub String);

fn invalid<T>(message: impl Into<String>) -> Result<T, InvalidRule> {
    Err(InvalidRule(message.into()))
}

/// What a condition looks at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum Field {
    /// The entry's title.
    EntryTitle,
    /// The entry's text (its HTML content as plain text, else its summary).
    EntryContent,
    /// The entry's link.
    EntryUrl,
    /// The entry's author.
    EntryAuthor,
    /// Any of the entry's categories (tags).
    EntryCategory,
    /// The feed's title as the user named it.
    FeedTitle,
    /// The feed's address.
    FeedUrl,
    /// The feed's website.
    SiteUrl,
    /// The name of any folder the subscription sits in, at any depth.
    Folder,
    /// The subscription's view (`articles`, `social`, … or `0` to `5`).
    View,
    /// `read`, `unread`, `starred` or `unstarred` (new entries are unread and
    /// unstarred).
    Status,
    /// Number of media items (images, videos).
    MediaCount,
    /// Longest audio or video duration, in seconds.
    AttachmentDuration,
}

/// The kind of value a field holds, which decides the valid operators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    /// Free text: contains, equals, regex…
    Text,
    /// A number: equals, greater, less.
    Number,
    /// A view.
    View,
    /// Read / starred state.
    Status,
}

impl Field {
    /// Every field, in the order an editor lists them.
    pub const ALL: [Field; 13] = [
        Field::EntryTitle,
        Field::EntryContent,
        Field::EntryUrl,
        Field::EntryAuthor,
        Field::EntryCategory,
        Field::FeedTitle,
        Field::FeedUrl,
        Field::SiteUrl,
        Field::Folder,
        Field::View,
        Field::Status,
        Field::MediaCount,
        Field::AttachmentDuration,
    ];

    /// The kind of value this field holds.
    pub fn kind(self) -> FieldKind {
        match self {
            Field::Status => FieldKind::Status,
            Field::View => FieldKind::View,
            Field::MediaCount | Field::AttachmentDuration => FieldKind::Number,
            _ => FieldKind::Text,
        }
    }

    /// The English name, for error messages (clients translate their own).
    pub fn label(self) -> &'static str {
        match self {
            Field::EntryTitle => "entry title",
            Field::EntryContent => "entry content",
            Field::EntryUrl => "entry URL",
            Field::EntryAuthor => "entry author",
            Field::EntryCategory => "entry category",
            Field::FeedTitle => "feed title",
            Field::FeedUrl => "feed URL",
            Field::SiteUrl => "site URL",
            Field::Folder => "folder",
            Field::View => "view",
            Field::Status => "status",
            Field::MediaCount => "number of media items",
            Field::AttachmentDuration => "audio/video length",
        }
    }

    /// The operators this field accepts.
    pub fn ops(self) -> &'static [Op] {
        match self.kind() {
            FieldKind::Text => &[Op::Contains, Op::NotContains, Op::Eq, Op::NotEq, Op::Regex],
            FieldKind::Number => &[Op::Eq, Op::NotEq, Op::Gt, Op::Lt],
            FieldKind::View => &[Op::Eq, Op::NotEq],
            FieldKind::Status => &[Op::Eq],
        }
    }
}

/// How a condition compares. Text comparisons ignore case (except `regex`,
/// where `(?i)` does that) and `eq` / `not_eq` ignore surrounding spaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum Op {
    /// The text contains the value.
    Contains,
    /// The text doesn't contain the value.
    NotContains,
    /// Equal.
    Eq,
    /// Not equal.
    NotEq,
    /// Greater than (numbers).
    Gt,
    /// Less than (numbers).
    Lt,
    /// The text matches the regular expression (Rust `regex` syntax).
    Regex,
}

impl Op {
    /// The English name, for error messages.
    pub fn label(self) -> &'static str {
        match self {
            Op::Contains => "contains",
            Op::NotContains => "does not contain",
            Op::Eq => "is",
            Op::NotEq => "is not",
            Op::Gt => "is greater than",
            Op::Lt => "is less than",
            Op::Regex => "matches regex",
        }
    }
}

/// One test on one field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Condition {
    /// What to look at.
    pub field: Field,
    /// How to compare.
    pub op: Op,
    /// Text, a number, a view (`articles`… or `0` to `5`) or a status
    /// (`read`, `unread`, `starred`, `unstarred`).
    #[serde(default)]
    pub value: String,
}

/// OR of AND groups: they match when every condition of at least one group
/// matches. No groups means "always".
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Conditions {
    /// The groups; each is a list of conditions that must all match.
    #[serde(default)]
    pub any: Vec<Vec<Condition>>,
}

/// Which of the user's subscriptions a rule looks at.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RuleScope {
    /// Every subscription.
    #[default]
    All,
    /// Subscriptions in a folder or any of its subfolders.
    Folder {
        /// The folder id.
        id: i64,
    },
    /// One feed (a subscription's `feed_id`).
    Feed {
        /// The feed id.
        id: i64,
    },
}

/// Which text a rewrite changes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum RewriteTarget {
    /// Title, summary and content.
    #[default]
    All,
    /// The title only.
    Title,
    /// Summary and content.
    Content,
}

/// What a matching rule does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    /// Mark as read on arrival.
    MarkRead,
    /// Star.
    Star,
    /// Add to Read later.
    ReadLater,
    /// Hide from every list and unread count (still opens by id).
    Hide,
    /// Send a live notification.
    Notify,
    /// Fetch the article from its website when the entry arrives (stored
    /// once for every reader of the feed), and open it in full text.
    FullText,
    /// Open the entry's website in the reader instead of the feed's text.
    OpenWebsite,
    /// Find and replace in the text shown to this user. The stored entry is
    /// unchanged, so search sees the original.
    Rewrite {
        /// Text to find (a regex when `regex` is true).
        from: String,
        /// Replacement; with `regex`, `$1` or `${name}` insert groups.
        #[serde(default)]
        to: String,
        /// Treat `from` as a regular expression (case-sensitive unless it
        /// starts with `(?i)`). Plain text matches ignoring case.
        #[serde(default)]
        regex: bool,
        /// Which text to change.
        #[serde(default)]
        target: RewriteTarget,
    },
}

impl Action {
    /// Whether this action changes the user's entry state (read, star, read
    /// later, hide): the ones "run on existing entries" applies.
    pub fn is_state(&self) -> bool {
        matches!(
            self,
            Action::MarkRead | Action::Star | Action::ReadLater | Action::Hide
        )
    }
}

/// When a rule runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum RuleTrigger {
    /// A refresh stores a new entry in a feed the user follows.
    #[default]
    NewEntry,
}

impl RuleTrigger {
    /// The stored spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            RuleTrigger::NewEntry => "new_entry",
        }
    }

    /// From the stored spelling.
    pub fn parse(s: &str) -> Option<Self> {
        (s == "new_entry").then_some(RuleTrigger::NewEntry)
    }
}

/// What a feed looks like to a rule, for one user (their title, folders and
/// view).
#[derive(Debug, Clone, Default)]
pub struct SourceCtx {
    /// The shared feed's id.
    pub feed_id: i64,
    /// The user's title for the feed.
    pub title: String,
    /// The feed's address.
    pub feed_url: String,
    /// The feed's website.
    pub site_url: String,
    /// The subscription's view.
    pub view: ViewType,
    /// The subscription's folder and all of its ancestors.
    pub folder_ids: Vec<i64>,
    /// Their names, in the same order.
    pub folder_names: Vec<String>,
}

/// What an entry looks like to a rule.
#[derive(Debug, Clone, Default)]
pub struct EntryCtx {
    /// The title.
    pub title: String,
    /// Plain text of the content (or summary). Only needed when a rule looks
    /// at [`Field::EntryContent`]; see [`CompiledConditions::needs_content`].
    pub content: String,
    /// The link.
    pub url: String,
    /// The author.
    pub author: String,
    /// The categories.
    pub categories: Vec<String>,
    /// Number of media items.
    pub media_count: usize,
    /// Longest media or attachment duration, in seconds.
    pub attachment_secs: u64,
    /// The user read it.
    pub read: bool,
    /// The user starred it.
    pub starred: bool,
}

impl EntryCtx {
    /// Plain text for [`EntryCtx::content`]: the HTML content as text, else
    /// the summary.
    pub fn content_text(content_html: Option<&str>, summary: Option<&str>) -> String {
        match content_html.filter(|h| !h.trim().is_empty()) {
            Some(html) => html_to_text(html),
            None => summary.unwrap_or_default().to_owned(),
        }
    }

    /// Media count and longest duration from the stored `media` and
    /// `attachments` JSON arrays.
    pub fn media_stats(media: &serde_json::Value, attachments: &serde_json::Value) -> (usize, u64) {
        let items = |v: &serde_json::Value| v.as_array().cloned().unwrap_or_default();
        let media = items(media);
        let longest = media
            .iter()
            .chain(items(attachments).iter())
            .filter_map(|m| m.get("duration_secs").and_then(serde_json::Value::as_u64))
            .max()
            .unwrap_or(0);
        (media.len(), longest)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status {
    Read,
    Unread,
    Starred,
    Unstarred,
}

#[derive(Debug)]
enum Matcher {
    Text(String),
    Number(f64),
    View(ViewType),
    Status(Status),
    Regex(Regex),
}

#[derive(Debug)]
struct CompiledCondition {
    field: Field,
    op: Op,
    m: Matcher,
}

fn chars(s: &str) -> usize {
    s.chars().count()
}

fn build_regex(pattern: &str, case_insensitive: bool) -> Result<Regex, InvalidRule> {
    RegexBuilder::new(pattern)
        .case_insensitive(case_insensitive)
        .size_limit(REGEX_SIZE_LIMIT)
        .dfa_size_limit(REGEX_SIZE_LIMIT)
        .build()
        .map_err(|e| match e {
            regex::Error::CompiledTooBig(_) => {
                InvalidRule(format!("the regex “{pattern}” is too complex"))
            }
            e => InvalidRule(format!("invalid regex “{pattern}”: {e}")),
        })
}

fn parse_view(value: &str) -> Option<ViewType> {
    let v = value.trim();
    ViewType::ALL
        .into_iter()
        .find(|t| t.as_str().eq_ignore_ascii_case(v))
        .or_else(|| match v.parse::<i64>() {
            Ok(n @ 0..=5) => Some(ViewType::from_i64(n)),
            _ => None,
        })
}

fn compile_condition(c: &Condition) -> Result<CompiledCondition, InvalidRule> {
    if !c.field.ops().contains(&c.op) {
        return invalid(format!(
            "“{}” can't be used with the {}",
            c.op.label(),
            c.field.label()
        ));
    }
    if chars(&c.value) > MAX_VALUE_CHARS {
        return invalid(format!(
            "a condition value can be at most {MAX_VALUE_CHARS} characters"
        ));
    }
    let m = match (c.field.kind(), c.op) {
        (FieldKind::Text, Op::Regex) => Matcher::Regex(build_regex(&c.value, false)?),
        (FieldKind::Text, _) => Matcher::Text(c.value.trim().to_lowercase()),
        (FieldKind::Number, _) => match c.value.trim().parse::<f64>() {
            Ok(n) if n.is_finite() => Matcher::Number(n),
            _ => return invalid(format!("the {} needs a number", c.field.label())),
        },
        (FieldKind::View, _) => Matcher::View(
            parse_view(&c.value)
                .ok_or_else(|| InvalidRule(format!("unknown view “{}”", c.value.trim())))?,
        ),
        (FieldKind::Status, _) => Matcher::Status(match c.value.trim() {
            "read" => Status::Read,
            "unread" => Status::Unread,
            "starred" => Status::Starred,
            "unstarred" => Status::Unstarred,
            v => return invalid(format!("unknown status “{v}”")),
        }),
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
            Field::EntryCategory => {
                let cats: Vec<&str> = e.categories.iter().map(String::as_str).collect();
                text(&cats)
            }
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
                Matcher::Status(Status::Read) => e.read,
                Matcher::Status(Status::Unread) => !e.read,
                Matcher::Status(Status::Starred) => e.starred,
                Matcher::Status(Status::Unstarred) => !e.starred,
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

/// Conditions compiled for evaluation (regexes built once).
#[derive(Debug, Default)]
pub struct CompiledConditions {
    groups: Vec<Vec<CompiledCondition>>,
}

impl CompiledConditions {
    /// Checks and compiles conditions.
    pub fn compile(c: &Conditions) -> Result<Self, InvalidRule> {
        if c.any.len() > MAX_GROUPS {
            return invalid(format!("at most {MAX_GROUPS} condition groups"));
        }
        if c.any.iter().map(Vec::len).sum::<usize>() > MAX_CONDITIONS {
            return invalid(format!("at most {MAX_CONDITIONS} conditions"));
        }
        if c.any.iter().any(Vec::is_empty) {
            return invalid("a condition group can't be empty");
        }
        let groups = c
            .any
            .iter()
            .map(|g| g.iter().map(compile_condition).collect())
            .collect::<Result<_, _>>()?;
        Ok(Self { groups })
    }

    /// Whether they match. No groups match everything.
    pub fn matches(&self, s: &SourceCtx, e: &EntryCtx) -> bool {
        self.groups.is_empty()
            || self
                .groups
                .iter()
                .any(|g| g.iter().all(|c| c.matches(s, e)))
    }

    /// Whether there are no conditions (everything matches).
    pub fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }

    /// Whether any condition looks at `field`.
    pub fn uses(&self, field: Field) -> bool {
        self.groups.iter().flatten().any(|c| c.field == field)
    }

    /// Whether [`EntryCtx::content`] must be filled in (converting HTML to
    /// text costs, so callers skip it when no condition needs it).
    pub fn needs_content(&self) -> bool {
        self.uses(Field::EntryContent)
    }
}

#[derive(Debug)]
struct CompiledRewrite {
    from: Regex,
    to: String,
    /// Insert `to` as is (no `$1` expansion).
    literal: bool,
    target: RewriteTarget,
}

/// The result of one bounded replace.
enum Replaced {
    Unchanged,
    Changed(String),
    TooBig,
}

impl CompiledRewrite {
    fn compile(
        from: &str,
        to: &str,
        regex: bool,
        target: RewriteTarget,
    ) -> Result<Self, InvalidRule> {
        if from.is_empty() {
            return invalid("a rewrite needs text to find");
        }
        if chars(from) > MAX_VALUE_CHARS || chars(to) > MAX_VALUE_CHARS {
            return invalid(format!(
                "rewrite text can be at most {MAX_VALUE_CHARS} characters"
            ));
        }
        let from = if regex {
            build_regex(from, false)?
        } else {
            build_regex(&regex::escape(from), true)?
        };
        Ok(Self {
            from,
            to: to.to_owned(),
            literal: !regex,
            target,
        })
    }

    /// Replaces every match, giving up when the result would grow past
    /// `budget` bytes (fixed per field for the whole chain of rewrites, so
    /// repeated rewrites can't compound).
    fn replace(&self, text: &str, budget: usize) -> Replaced {
        let mut out = String::new();
        let mut last = 0;
        let mut changed = false;
        for caps in self.from.captures_iter(text) {
            let Some(m) = caps.get(0) else { continue };
            out.push_str(&text[last..m.start()]);
            if self.literal {
                out.push_str(&self.to);
            } else {
                caps.expand(&self.to, &mut out);
            }
            last = m.end();
            changed = true;
            if out.len() > budget {
                return Replaced::TooBig;
            }
        }
        if !changed {
            return Replaced::Unchanged;
        }
        out.push_str(&text[last..]);
        if out.len() > budget {
            Replaced::TooBig
        } else {
            Replaced::Changed(out)
        }
    }

    fn apply(&self, field: &mut Option<String>, budget: usize) -> bool {
        let Some(text) = field.as_deref() else {
            return false;
        };
        match self.replace(text, budget) {
            Replaced::Changed(out) => {
                *field = Some(out);
                true
            }
            Replaced::Unchanged | Replaced::TooBig => false,
        }
    }
}

/// A rule ready to evaluate.
#[derive(Debug)]
pub struct CompiledRule {
    /// The stored rule's id (0 for an unsaved one).
    pub id: i64,
    /// Which subscriptions it looks at.
    pub scope: RuleScope,
    /// What it does.
    pub actions: Vec<Action>,
    conditions: CompiledConditions,
    rewrites: Vec<CompiledRewrite>,
}

impl CompiledRule {
    /// Checks and compiles a rule.
    pub fn compile(
        id: i64,
        scope: RuleScope,
        conditions: &Conditions,
        actions: Vec<Action>,
    ) -> Result<Self, InvalidRule> {
        if actions.is_empty() {
            return invalid("choose at least one thing for the rule to do");
        }
        Self::preview(id, scope, conditions, actions)
    }

    /// Like [`CompiledRule::compile`] but allows no actions: for previewing
    /// conditions in an editor before any action is chosen.
    pub fn preview(
        id: i64,
        scope: RuleScope,
        conditions: &Conditions,
        actions: Vec<Action>,
    ) -> Result<Self, InvalidRule> {
        if actions.len() > MAX_ACTIONS {
            return invalid(format!("a rule can do at most {MAX_ACTIONS} things"));
        }
        let conditions = CompiledConditions::compile(conditions)?;
        let rewrites = actions
            .iter()
            .filter_map(|a| match a {
                Action::Rewrite {
                    from,
                    to,
                    regex,
                    target,
                } => Some(CompiledRewrite::compile(from, to, *regex, *target)),
                _ => None,
            })
            .collect::<Result<_, _>>()?;
        Ok(Self {
            id,
            scope,
            actions,
            conditions,
            rewrites,
        })
    }

    /// Whether the entry's feed is in the rule's scope.
    pub fn in_scope(&self, s: &SourceCtx) -> bool {
        match self.scope {
            RuleScope::All => true,
            RuleScope::Folder { id } => s.folder_ids.contains(&id),
            RuleScope::Feed { id } => s.feed_id == id,
        }
    }

    /// Whether the rule applies to the entry (scope and conditions).
    pub fn matches(&self, s: &SourceCtx, e: &EntryCtx) -> bool {
        self.in_scope(s) && self.conditions.matches(s, e)
    }

    /// The compiled conditions.
    pub fn conditions(&self) -> &CompiledConditions {
        &self.conditions
    }

    /// Whether the rule rewrites text.
    pub fn has_rewrites(&self) -> bool {
        !self.rewrites.is_empty()
    }

    /// Whether the rule has actions that act on arrival (state changes or
    /// notify), as opposed to only rewrites.
    pub fn acts_on_arrival(&self) -> bool {
        self.actions
            .iter()
            .any(|a| a.is_state() || matches!(a, Action::Notify | Action::FullText))
    }

    /// Whether the rule changes how the reader opens an entry (full text or
    /// the website), which is decided when the entry is served.
    pub fn sets_open_mode(&self) -> bool {
        self.actions
            .iter()
            .any(|a| matches!(a, Action::FullText | Action::OpenWebsite))
    }
}

/// Checks a rule before it is saved: its name, conditions and actions.
pub fn validate(
    name: &str,
    conditions: &Conditions,
    actions: &[Action],
) -> Result<(), InvalidRule> {
    validate_name(name, "rule")?;
    CompiledRule::compile(0, RuleScope::All, conditions, actions.to_vec()).map(|_| ())
}

/// Checks a rule or smart folder name: 1 to [`MAX_NAME_CHARS`] characters.
pub fn validate_name(name: &str, what: &str) -> Result<(), InvalidRule> {
    let name = name.trim();
    if name.is_empty() {
        return invalid(format!("give the {what} a name"));
    }
    if chars(name) > MAX_NAME_CHARS {
        return invalid(format!(
            "a {what} name can be at most {MAX_NAME_CHARS} characters"
        ));
    }
    Ok(())
}

/// The state changes and notifications a set of matching rules asks for,
/// for one entry.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Outcome {
    /// Mark as read.
    pub mark_read: bool,
    /// Star.
    pub star: bool,
    /// Add to Read later.
    pub read_later: bool,
    /// Hide.
    pub hide: bool,
    /// Notify (never for a hidden entry).
    pub notify: bool,
    /// Fetch the full text.
    pub full_text: bool,
    /// Open the website in the reader.
    pub open_website: bool,
}

impl Outcome {
    /// Whether any state changes.
    pub fn changes_state(&self) -> bool {
        self.mark_read || self.star || self.read_later || self.hide
    }
}

/// Merges the actions of every matching rule. Rewrites are not part of it
/// (see [`rewrite`]); a hidden entry is never notified.
pub fn outcome<'a>(rules: impl IntoIterator<Item = &'a CompiledRule>) -> Outcome {
    let mut o = Outcome::default();
    for action in rules.into_iter().flat_map(|r| &r.actions) {
        match action {
            Action::MarkRead => o.mark_read = true,
            Action::Star => o.star = true,
            Action::ReadLater => o.read_later = true,
            Action::Hide => o.hide = true,
            Action::Notify => o.notify = true,
            Action::FullText => o.full_text = true,
            Action::OpenWebsite => o.open_website = true,
            Action::Rewrite { .. } => {}
        }
    }
    o.notify &= !o.hide;
    o
}

/// The text of an entry a rewrite may change.
#[derive(Debug)]
pub struct RewriteFields<'a> {
    /// The title.
    pub title: &'a mut Option<String>,
    /// The plain-text summary.
    pub summary: &'a mut Option<String>,
    /// The HTML content; `None` when not served (timeline rows).
    pub content_html: Option<&'a mut Option<String>>,
}

/// Applies the rewrites of `rules` (which the caller has checked match) in
/// order. Rewritten HTML is sanitised again, like feed HTML, since a
/// replacement can introduce any markup. Returns whether anything changed.
pub fn rewrite<'a>(
    rules: impl IntoIterator<Item = &'a CompiledRule>,
    f: RewriteFields<'_>,
) -> bool {
    let RewriteFields {
        title,
        summary,
        mut content_html,
    } = f;
    let mut changed = false;
    let mut html_changed = false;
    // Budgets come from the original text, before any rewrite.
    let title_budget = rewrite_budget(title.as_deref(), MAX_REWRITTEN_TITLE);
    let summary_budget = rewrite_budget(summary.as_deref(), MAX_REWRITTEN_SUMMARY);
    let original_html = content_html.as_deref().and_then(|h| h.clone());
    let html_budget = rewrite_budget(original_html.as_deref(), MAX_REWRITTEN_HTML);
    for rw in rules.into_iter().flat_map(|r| &r.rewrites) {
        if matches!(rw.target, RewriteTarget::All | RewriteTarget::Title) {
            changed |= rw.apply(title, title_budget);
        }
        if matches!(rw.target, RewriteTarget::All | RewriteTarget::Content) {
            changed |= rw.apply(summary, summary_budget);
            if let Some(html) = content_html.as_deref_mut() {
                html_changed |= rw.apply(html, html_budget);
            }
        }
    }
    if html_changed && let Some(Some(html)) = content_html {
        let clean = sanitize_html(html, None);
        // Sanitising can grow text (escaping stray markup); past the hard
        // ceiling, keep the feed's own HTML instead.
        if clean.len() <= MAX_REWRITTEN_HTML {
            *html = clean;
        } else if let Some(original) = original_html {
            *html = original;
            html_changed = false;
        }
    }
    changed || html_changed
}

/// A smart folder's saved query: SQL narrows by the simple parts, then the
/// rules engine checks `conditions` on each candidate.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SmartQuery {
    /// Only unread entries.
    #[serde(default)]
    pub unread_only: bool,
    /// Only subscriptions with this view (0 to 5).
    #[serde(default)]
    pub view: Option<i16>,
    /// Only feeds in this folder or its subfolders.
    #[serde(default)]
    pub folder_id: Option<i64>,
    /// Only entries from the last this many days (1 to 3650).
    #[serde(default)]
    pub max_age_days: Option<u32>,
    /// Search words, as in the timeline's search box (whole words,
    /// `"phrases"`, `or`, `-excluded`); at most 200 characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search: Option<String>,
    /// Rule conditions every entry must match.
    #[serde(default)]
    pub conditions: Conditions,
}

/// Longest smart folder search, in characters (the timeline search's limit).
pub const MAX_SEARCH_CHARS: usize = 200;

impl SmartQuery {
    /// The search words, trimmed; `None` when there are none.
    pub fn search_words(&self) -> Option<&str> {
        self.search
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    /// Checks the query and compiles its conditions.
    pub fn compile(&self) -> Result<CompiledConditions, InvalidRule> {
        if self
            .search_words()
            .is_some_and(|s| chars(s) > MAX_SEARCH_CHARS)
        {
            return invalid(format!(
                "search words can be at most {MAX_SEARCH_CHARS} characters"
            ));
        }
        if self.view.is_some_and(|v| !(0..=5).contains(&v)) {
            return invalid("view must be 0 to 5");
        }
        if self.max_age_days.is_some_and(|d| !(1..=3650).contains(&d)) {
            return invalid("max_age_days must be 1 to 3650");
        }
        CompiledConditions::compile(&self.conditions)
    }
}

/// Convenience for callers holding the rules of one user: the ones that
/// match an entry.
pub fn matching<'a>(
    rules: &'a [CompiledRule],
    s: &'a SourceCtx,
    e: &'a EntryCtx,
) -> impl Iterator<Item = &'a CompiledRule> + 'a {
    rules.iter().filter(move |r| r.matches(s, e))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(conds: Vec<Vec<Condition>>, actions: Vec<Action>) -> CompiledRule {
        CompiledRule::compile(1, RuleScope::All, &Conditions { any: conds }, actions).unwrap()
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
            feed_id: 1,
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
            categories: vec!["Release".into(), "Compiler".into()],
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
            vec![Action::Star],
        );
        assert!(r.matches(&src(), &entry("Rust 1.90 Release")));
        assert!(!r.matches(&src(), &entry("Weekly news")));
        // Empty conditions match everything; scope still applies.
        let mut all = rule(vec![], vec![Action::MarkRead]);
        assert!(all.matches(&src(), &entry("x")));
        all.scope = RuleScope::Folder { id: 99 };
        assert!(!all.matches(&src(), &entry("x")));
        all.scope = RuleScope::Folder { id: 3 };
        assert!(all.matches(&src(), &entry("x")), "ancestor folders count");
        all.scope = RuleScope::Feed { id: 1 };
        assert!(all.matches(&src(), &entry("x")));
        all.scope = RuleScope::Feed { id: 2 };
        assert!(!all.matches(&src(), &entry("x")));
    }

    #[test]
    fn typed_fields() {
        let s = src();
        let e = entry("x");
        let yes = |cond| rule(vec![vec![cond]], vec![Action::Star]).matches(&s, &e);
        assert!(yes(c(Field::View, Op::Eq, "articles")));
        assert!(yes(c(Field::View, Op::Eq, "0")));
        assert!(yes(c(Field::View, Op::NotEq, "videos")));
        assert!(yes(c(Field::AttachmentDuration, Op::Lt, "300")));
        assert!(yes(c(Field::Status, Op::Eq, "unread")));
        assert!(!yes(c(Field::Status, Op::Eq, "starred")));
        assert!(yes(c(Field::FeedTitle, Op::NotContains, "python")));
        assert!(yes(c(Field::EntryCategory, Op::Eq, "compiler")));
        assert!(!yes(c(Field::EntryCategory, Op::Contains, "sponsored")));
        assert!(yes(c(Field::EntryCategory, Op::NotContains, "sponsored")));
        assert!(yes(c(Field::FeedUrl, Op::Contains, "RUST-LANG")));
        // Regex is case-sensitive unless asked.
        assert!(!yes(c(Field::EntryContent, Op::Regex, "ASYNC")));
        assert!(yes(c(Field::EntryContent, Op::Regex, "(?i)ASYNC")));
    }

    #[test]
    fn validation_catches_mistakes() {
        let check = |conds: Vec<Vec<Condition>>, actions: Vec<Action>| {
            validate("x", &Conditions { any: conds }, &actions)
        };
        let star = || vec![Action::Star];
        assert!(check(vec![vec![c(Field::EntryTitle, Op::Regex, "(")]], star()).is_err());
        assert!(check(vec![vec![c(Field::MediaCount, Op::Gt, "many")]], star()).is_err());
        assert!(check(vec![vec![c(Field::MediaCount, Op::Gt, "NaN")]], star()).is_err());
        assert!(check(vec![vec![c(Field::View, Op::Gt, "articles")]], star()).is_err());
        assert!(check(vec![vec![c(Field::View, Op::Eq, "comics")]], star()).is_err());
        assert!(check(vec![vec![c(Field::Status, Op::Eq, "maybe")]], star()).is_err());
        assert!(check(vec![vec![]], star()).is_err(), "empty group");
        assert!(check(vec![], vec![]).is_err(), "no actions");
        assert!(validate(" ", &Conditions::default(), &star()).is_err());
        assert!(validate(&"x".repeat(201), &Conditions::default(), &star()).is_err());
        let long = c(Field::EntryTitle, Op::Contains, &"x".repeat(1001));
        assert!(check(vec![vec![long]], star()).is_err());
        let many = vec![vec![c(Field::EntryTitle, Op::Contains, "x")]; 21];
        assert!(check(many, star()).is_err());
        let rewrite = |from: &str, regex| Action::Rewrite {
            from: from.into(),
            to: String::new(),
            regex,
            target: RewriteTarget::All,
        };
        assert!(check(vec![], vec![rewrite("", false)]).is_err());
        assert!(check(vec![], vec![rewrite("(", true)]).is_err());
        assert!(check(vec![], vec![rewrite("(", false)]).is_ok(), "literal");
        // Huge compiled programs are refused rather than built.
        assert!(check(vec![], vec![rewrite(r"\w{1000}\w{1000}\w{1000}", true)]).is_err());
        assert!(check(vec![vec![c(Field::EntryTitle, Op::Eq, "x")]], star()).is_ok());
    }

    #[test]
    fn each_field_takes_only_its_operators_and_values() {
        const OPS: [Op; 7] = [
            Op::Contains,
            Op::NotContains,
            Op::Eq,
            Op::NotEq,
            Op::Gt,
            Op::Lt,
            Op::Regex,
        ];
        // A value each kind accepts, so only the operator decides.
        let good = |f: Field| match f.kind() {
            FieldKind::Text => "rust",
            FieldKind::Number => "3",
            FieldKind::View => "pictures",
            FieldKind::Status => "starred",
        };
        for field in Field::ALL {
            for op in OPS {
                let ok = CompiledConditions::compile(&Conditions {
                    any: vec![vec![c(field, op, good(field))]],
                })
                .is_ok();
                assert_eq!(ok, field.ops().contains(&op), "{field:?} {op:?}");
            }
        }
        // Per kind: text takes anything, numbers need numbers, views and
        // statuses come from fixed lists (any case for views, 0 to 5 too).
        let compiles = |f, op, v| {
            CompiledConditions::compile(&Conditions {
                any: vec![vec![c(f, op, v)]],
            })
            .is_ok()
        };
        assert!(compiles(Field::MediaCount, Op::Gt, " 2 "));
        assert!(compiles(Field::AttachmentDuration, Op::Lt, "90.5"));
        assert!(!compiles(Field::AttachmentDuration, Op::Lt, ""));
        assert!(!compiles(Field::MediaCount, Op::Eq, "inf"));
        assert!(compiles(Field::View, Op::Eq, "Videos"));
        assert!(compiles(Field::View, Op::NotEq, "5"));
        assert!(!compiles(Field::View, Op::Eq, "6"));
        for status in ["read", "unread", "starred", "unstarred"] {
            assert!(compiles(Field::Status, Op::Eq, status));
        }
        assert!(
            !compiles(Field::Status, Op::Eq, "Read"),
            "statuses are lower case"
        );
        assert!(
            compiles(Field::Folder, Op::Eq, ""),
            "an empty text value is allowed"
        );
        assert!(!compiles(Field::EntryUrl, Op::Regex, "[a-"));
        // The editor's field order covers every field exactly once.
        let mut seen = Field::ALL.to_vec();
        seen.dedup();
        assert_eq!(seen.len(), 13);
    }

    #[test]
    fn full_text_and_website_actions() {
        let ft = rule(vec![], vec![Action::FullText]);
        let web = rule(vec![], vec![Action::OpenWebsite, Action::MarkRead]);
        let o = outcome([&ft, &web]);
        assert!(o.full_text && o.open_website && o.mark_read);
        assert!(!outcome([&ft]).changes_state(), "not a state change");
        assert!(ft.acts_on_arrival(), "full text is queued on arrival");
        assert!(ft.sets_open_mode() && web.sets_open_mode());
        let website_only = rule(vec![], vec![Action::OpenWebsite]);
        assert!(!website_only.acts_on_arrival(), "decided when served");
        assert!(!Action::FullText.is_state() && !Action::OpenWebsite.is_state());
        let actions: Vec<Action> =
            serde_json::from_str(r#"[{"type": "full_text"}, {"type": "open_website"}]"#).unwrap();
        assert_eq!(actions, vec![Action::FullText, Action::OpenWebsite]);
    }

    #[test]
    fn smart_folder_search_words() {
        let q: SmartQuery = serde_json::from_str(r#"{"search": "  rust -python "}"#).unwrap();
        assert_eq!(q.search_words(), Some("rust -python"));
        assert!(q.compile().is_ok());
        let blank = SmartQuery {
            search: Some("   ".into()),
            ..Default::default()
        };
        assert_eq!(blank.search_words(), None);
        let long = SmartQuery {
            search: Some("w".repeat(MAX_SEARCH_CHARS + 1)),
            ..Default::default()
        };
        assert!(long.compile().is_err());
        // Left out of the stored JSON when unset.
        let json = serde_json::to_value(SmartQuery::default()).unwrap();
        assert!(json.get("search").is_none());
    }

    #[test]
    fn rewrites_literal_and_regex() {
        let r = rule(
            vec![],
            vec![
                Action::Rewrite {
                    from: "[Sponsored]".into(),
                    to: "".into(),
                    regex: false,
                    target: RewriteTarget::Title,
                },
                Action::Rewrite {
                    from: r"utm_\w+=\w+&?".into(),
                    to: "".into(),
                    regex: true,
                    target: RewriteTarget::Content,
                },
                Action::Rewrite {
                    from: "cost".into(),
                    to: "$5".into(),
                    regex: false,
                    target: RewriteTarget::All,
                },
                Action::Rewrite {
                    from: r"(\d+) items".into(),
                    to: "$1 things".into(),
                    regex: true,
                    target: RewriteTarget::Content,
                },
            ],
        );
        let mut title = Some("[sponsored] Great cost".to_owned());
        let mut summary = Some("3 items at no cost".to_owned());
        let mut html = Some(r#"<a href="https://x.test/?utm_source=rss&id=1">x</a>"#.to_owned());
        assert!(rewrite(
            [&r],
            RewriteFields {
                title: &mut title,
                summary: &mut summary,
                content_html: Some(&mut html),
            }
        ));
        assert_eq!(title.as_deref(), Some(" Great $5"));
        assert_eq!(summary.as_deref(), Some("3 things at no $5"));
        assert_eq!(
            html.as_deref(),
            Some(r#"<a href="https://x.test/?id=1" rel="noopener noreferrer nofollow">x</a>"#)
        );

        // Rewritten markup is cleaned again.
        let evil = rule(
            vec![],
            vec![Action::Rewrite {
                from: "cost".into(),
                to: r#"<script>alert(1)</script><iframe src="https://evil.test"></iframe>"#.into(),
                regex: false,
                target: RewriteTarget::Content,
            }],
        );
        let mut html = Some("<p>cost</p>".to_owned());
        rewrite(
            [&evil],
            RewriteFields {
                title: &mut None,
                summary: &mut None,
                content_html: Some(&mut html),
            },
        );
        let html = html.unwrap();
        assert!(
            !html.contains("<script") && !html.contains("evil.test"),
            "{html}"
        );

        // Nothing matched: nothing changes.
        let mut title = Some("plain".to_owned());
        assert!(!rewrite(
            [&r],
            RewriteFields {
                title: &mut title,
                summary: &mut None,
                content_html: None,
            }
        ));
    }

    #[test]
    fn rewrites_cannot_blow_up() {
        let r = rule(
            vec![],
            vec![Action::Rewrite {
                from: "a".into(),
                to: "b".repeat(1000),
                regex: false,
                target: RewriteTarget::Title,
            }],
        );
        let input = "a".repeat(10_000);
        let mut title = Some(input.clone());
        rewrite(
            [&r],
            RewriteFields {
                title: &mut title,
                summary: &mut None,
                content_html: None,
            },
        );
        assert_eq!(title.as_deref(), Some(input.as_str()), "skipped, kept");
        // A pattern that matches empty text is fine too.
        let empty = rule(
            vec![],
            vec![Action::Rewrite {
                from: "x*".into(),
                to: "-".into(),
                regex: true,
                target: RewriteTarget::Title,
            }],
        );
        let mut title = Some("ab".to_owned());
        rewrite(
            [&empty],
            RewriteFields {
                title: &mut title,
                summary: &mut None,
                content_html: None,
            },
        );
        assert_eq!(title.as_deref(), Some("-a-b-"));
    }

    #[test]
    fn outcome_merges_actions() {
        let a = rule(vec![], vec![Action::MarkRead, Action::Notify]);
        let b = rule(vec![], vec![Action::Star, Action::ReadLater]);
        let o = outcome([&a, &b]);
        assert!(o.mark_read && o.star && o.read_later && o.notify && !o.hide);
        assert!(o.changes_state());
        // Hidden entries aren't announced.
        let h = rule(vec![], vec![Action::Hide]);
        let o = outcome([&a, &h]);
        assert!(o.hide && !o.notify);
        let rw = rule(
            vec![],
            vec![Action::Rewrite {
                from: "x".into(),
                to: "y".into(),
                regex: false,
                target: RewriteTarget::All,
            }],
        );
        assert!(!outcome([&rw]).changes_state());
        assert!(rw.has_rewrites() && !rw.acts_on_arrival());
        assert!(a.acts_on_arrival());
    }

    #[test]
    fn json_shapes() {
        let conditions: Conditions = serde_json::from_str(
            r#"{"any": [[{"field": "entry_title", "op": "contains", "value": "rust"}]]}"#,
        )
        .unwrap();
        assert_eq!(conditions.any[0][0].field, Field::EntryTitle);
        let actions: Vec<Action> = serde_json::from_str(
            r#"[{"type": "mark_read"}, {"type": "hide"},
                {"type": "rewrite", "from": "a", "to": "b", "regex": true, "target": "title"}]"#,
        )
        .unwrap();
        assert_eq!(actions.len(), 3);
        assert!(serde_json::from_str::<Action>(r#"{"type": "webhook"}"#).is_err());
        let scope: RuleScope = serde_json::from_str(r#"{"kind": "folder", "id": 4}"#).unwrap();
        assert_eq!(scope, RuleScope::Folder { id: 4 });
        let q: SmartQuery = serde_json::from_str(r#"{"unread_only": true}"#).unwrap();
        assert!(q.unread_only && q.conditions.any.is_empty());
        assert!(
            SmartQuery {
                view: Some(9),
                ..Default::default()
            }
            .compile()
            .is_err()
        );
        assert!(
            SmartQuery {
                max_age_days: Some(0),
                ..Default::default()
            }
            .compile()
            .is_err()
        );
    }

    #[test]
    fn entry_context_helpers() {
        assert_eq!(
            EntryCtx::content_text(Some("<p>Hello <b>you</b></p>"), Some("s")),
            "Hello you"
        );
        assert_eq!(EntryCtx::content_text(None, Some("s")), "s");
        let media = serde_json::json!([{"url": "a"}, {"url": "b", "duration_secs": 30}]);
        let att = serde_json::json!([{"url": "c", "duration_secs": 90}]);
        assert_eq!(EntryCtx::media_stats(&media, &att), (2, 90));
        assert_eq!(
            EntryCtx::media_stats(&serde_json::Value::Null, &serde_json::json!([])),
            (0, 0)
        );
    }

    #[test]
    fn chained_rewrites_cannot_compound() {
        // Twenty doubling rewrites: each step alone would pass a per-step
        // check, but the chain is held to one budget from the original.
        let actions: Vec<Action> = (0..20)
            .map(|_| Action::Rewrite {
                from: "(?s).".into(),
                to: "$0$0".into(),
                regex: true,
                target: RewriteTarget::All,
            })
            .collect();
        let rule =
            CompiledRule::compile(0, RuleScope::All, &Conditions::default(), actions).unwrap();
        let mut title = Some("abcd".repeat(500));
        let mut summary = None;
        let mut html = Some("<p>x</p>".repeat(1000));
        rewrite(
            [&rule],
            RewriteFields {
                title: &mut title,
                summary: &mut summary,
                content_html: Some(&mut html),
            },
        );
        assert!(title.unwrap().len() <= MAX_REWRITTEN_TITLE);
        assert!(html.unwrap().len() <= MAX_REWRITTEN_HTML);
    }
}
