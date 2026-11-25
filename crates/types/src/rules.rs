//! Automation rules ("actions"): when an entry arrives (or is starred) and
//! matches the conditions, apply operations to it.

use serde::{Deserialize, Serialize};

use crate::ViewType;

/// When a rule runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum RuleTrigger {
    /// A new entry arrives from a feed or an inbox.
    #[default]
    NewEntry,
    /// You star an entry (e.g. forward starred entries to a webhook).
    Starred,
}

/// Which subscriptions a rule looks at.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RuleScope {
    #[default]
    All,
    /// A folder and everything nested inside it.
    Folder { id: i64 },
}

/// What a condition looks at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum Field {
    /// `read` or `starred`.
    Status,
    View,
    FeedTitle,
    /// Any folder the feed sits in, at any depth.
    Folder,
    SiteUrl,
    FeedUrl,
    EntryTitle,
    EntryContent,
    EntryUrl,
    EntryAuthor,
    /// Number of media items (images, videos).
    MediaCount,
    /// Longest attachment duration, in seconds.
    AttachmentDuration,
}

/// The kind of value a field holds, which decides the valid operators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    Text,
    Number,
    View,
    Status,
}

impl Field {
    pub const ALL: [Field; 12] = [
        Field::EntryTitle,
        Field::EntryContent,
        Field::EntryUrl,
        Field::EntryAuthor,
        Field::FeedTitle,
        Field::FeedUrl,
        Field::SiteUrl,
        Field::Folder,
        Field::View,
        Field::Status,
        Field::MediaCount,
        Field::AttachmentDuration,
    ];

    pub fn kind(self) -> FieldKind {
        match self {
            Field::Status => FieldKind::Status,
            Field::View => FieldKind::View,
            Field::MediaCount | Field::AttachmentDuration => FieldKind::Number,
            _ => FieldKind::Text,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Field::Status => "Status",
            Field::View => "View",
            Field::FeedTitle => "Feed title",
            Field::Folder => "Folder",
            Field::SiteUrl => "Site URL",
            Field::FeedUrl => "Feed URL",
            Field::EntryTitle => "Entry title",
            Field::EntryContent => "Entry content",
            Field::EntryUrl => "Entry URL",
            Field::EntryAuthor => "Entry author",
            Field::MediaCount => "Number of media items",
            Field::AttachmentDuration => "Audio/video length (seconds)",
        }
    }

    pub fn ops(self) -> &'static [Op] {
        match self.kind() {
            FieldKind::Text => &[Op::Contains, Op::NotContains, Op::Eq, Op::NotEq, Op::Regex],
            FieldKind::Number => &[Op::Eq, Op::NotEq, Op::Gt, Op::Lt],
            FieldKind::View => &[Op::Eq, Op::NotEq],
            FieldKind::Status => &[Op::Eq],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum Op {
    Contains,
    NotContains,
    Eq,
    NotEq,
    Gt,
    Lt,
    Regex,
}

impl Op {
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Condition {
    pub field: Field,
    pub op: Op,
    /// Text, a number, a view name (`articles`…) or a status (`read`, `starred`).
    #[serde(default)]
    pub value: String,
}

/// OR of AND groups: the rule matches if every condition of at least one
/// group matches. No groups means "always".
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Conditions {
    #[serde(default)]
    pub any: Vec<Vec<Condition>>,
}

/// Which text a rewrite changes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum RewriteTarget {
    /// Title, description and body.
    #[default]
    All,
    Title,
    Content,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Rewrite {
    pub from: String,
    #[serde(default)]
    pub to: String,
    /// Treat `from` as a regular expression (`to` may use `$1`…).
    #[serde(default)]
    pub regex: bool,
    #[serde(default)]
    pub target: RewriteTarget,
}

/// What a matching rule does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Operation {
    /// Fetch the full article from the website.
    FullText,
    /// Open the entry as the original website.
    SourceContent,
    /// Send a notification.
    Notify,
    /// Mark as read on arrival ("silence").
    MarkRead,
    /// Hide from every list (kept in the database, findable by search).
    Block,
    Star,
    ReadLater,
    Rewrite {
        rules: Vec<Rewrite>,
    },
    /// POST `{entry, feed, view}` as JSON to each URL.
    Webhook {
        urls: Vec<String>,
    },
    /// Summarise with AI in the background.
    Summarize,
    /// Translate with AI in the background (`language` empty = the AI output
    /// language).
    Translate {
        #[serde(default)]
        language: String,
    },
}

impl Operation {
    pub fn label(&self) -> &'static str {
        match self {
            Operation::FullText => "Fetch full text",
            Operation::SourceContent => "Open the website",
            Operation::Notify => "Notify me",
            Operation::MarkRead => "Mark as read",
            Operation::Block => "Hide",
            Operation::Star => "Star",
            Operation::ReadLater => "Add to Read later",
            Operation::Rewrite { .. } => "Rewrite text",
            Operation::Webhook { .. } => "Send to webhooks",
            Operation::Summarize => "Summarize with AI",
            Operation::Translate { .. } => "Translate with AI",
        }
    }
}

/// A stored rule.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Rule {
    pub id: i64,
    pub name: String,
    pub enabled: bool,
    pub sort_order: f64,
    #[serde(default)]
    pub trigger: RuleTrigger,
    #[serde(default)]
    pub scope: RuleScope,
    #[serde(default)]
    pub conditions: Conditions,
    #[serde(default)]
    pub operations: Vec<Operation>,
    pub created_at: i64,
    /// Also the version for optimistic concurrency: send it back on update.
    pub updated_at: i64,
}

/// Create or replace a rule. `updated_at` is the version you edited; if the
/// rule changed since (another device), the server answers 409.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RuleInput {
    pub name: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub trigger: RuleTrigger,
    #[serde(default)]
    pub scope: RuleScope,
    #[serde(default)]
    pub conditions: Conditions,
    #[serde(default)]
    pub operations: Vec<Operation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sort_order: Option<f64>,
    /// Version check for updates; omit to overwrite.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<i64>,
}

fn yes() -> bool {
    true
}

impl From<&Rule> for RuleInput {
    fn from(r: &Rule) -> Self {
        RuleInput {
            name: r.name.clone(),
            enabled: r.enabled,
            trigger: r.trigger,
            scope: r.scope.clone(),
            conditions: r.conditions.clone(),
            operations: r.operations.clone(),
            sort_order: Some(r.sort_order),
            updated_at: Some(r.updated_at),
        }
    }
}

/// Result of testing a rule against recent entries.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RuleTestResult {
    /// Entries checked (most recent first).
    pub checked: usize,
    pub matched: usize,
    /// Up to 20 matching entries: (id, title).
    pub samples: Vec<(i64, String)>,
}

/// Result of applying a rule to existing entries.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RuleRunResult {
    pub checked: usize,
    pub matched: usize,
}

/// An in-app notification (also sent to the configured channels).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "sqlx", derive(sqlx::FromRow))]
pub struct Notification {
    pub id: i64,
    pub entry_id: Option<i64>,
    pub title: String,
    pub body: Option<String>,
    pub read_at: Option<i64>,
    pub created_at: i64,
}

/// Parse a view name as used in conditions (`articles`, `social`…).
pub fn view_from_str(s: &str) -> Option<ViewType> {
    ViewType::ALL.into_iter().find(|v| v.as_str() == s)
}
