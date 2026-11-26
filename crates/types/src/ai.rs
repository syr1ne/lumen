//! AI: providers (always the user's own keys or a local model), the model used
//! for each task, settings, summaries, translations, chat, shortcuts and
//! scheduled tasks.

use serde::{Deserialize, Serialize};

// ── Providers ───────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    OpenAi,
    Anthropic,
    /// Google Gemini (through its OpenAI-compatible endpoint).
    Google,
    OpenRouter,
    /// A local Ollama server: no key, nothing leaves the machine.
    Ollama,
    /// Any server that speaks the OpenAI chat-completions API (LM Studio,
    /// llama.cpp, vLLM, Together, Groq, a gateway…).
    Compatible,
}

impl ProviderKind {
    pub const ALL: [ProviderKind; 6] = [
        ProviderKind::Anthropic,
        ProviderKind::OpenAi,
        ProviderKind::Google,
        ProviderKind::OpenRouter,
        ProviderKind::Ollama,
        ProviderKind::Compatible,
    ];
    pub fn label(self) -> &'static str {
        match self {
            ProviderKind::OpenAi => "OpenAI",
            ProviderKind::Anthropic => "Anthropic",
            ProviderKind::Google => "Google Gemini",
            ProviderKind::OpenRouter => "OpenRouter",
            ProviderKind::Ollama => "Ollama (local)",
            ProviderKind::Compatible => "OpenAI-compatible",
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            ProviderKind::OpenAi => "open_ai",
            ProviderKind::Anthropic => "anthropic",
            ProviderKind::Google => "google",
            ProviderKind::OpenRouter => "open_router",
            ProviderKind::Ollama => "ollama",
            ProviderKind::Compatible => "compatible",
        }
    }
    /// The API base used when none is set.
    pub fn default_base_url(self) -> Option<&'static str> {
        match self {
            ProviderKind::OpenAi => Some("https://api.openai.com/v1"),
            ProviderKind::Anthropic => Some("https://api.anthropic.com"),
            ProviderKind::Google => Some("https://generativelanguage.googleapis.com/v1beta/openai"),
            ProviderKind::OpenRouter => Some("https://openrouter.ai/api/v1"),
            ProviderKind::Ollama => Some("http://localhost:11434/v1"),
            ProviderKind::Compatible => None,
        }
    }
    pub fn needs_key(self) -> bool {
        !matches!(self, ProviderKind::Ollama | ProviderKind::Compatible)
    }
    /// A sensible model to start with (the user can pick any other).
    pub fn suggested_model(self, task: AiTask) -> &'static str {
        match (self, task) {
            (_, AiTask::Transcription) => match self {
                ProviderKind::OpenAi => "gpt-4o-mini-transcribe",
                _ => "",
            },
            (ProviderKind::Anthropic, AiTask::Embeddings) => "",
            (ProviderKind::Anthropic, _) => "claude-opus-5-5",
            (ProviderKind::OpenAi, AiTask::Embeddings) => "text-embedding-3-small",
            (ProviderKind::OpenAi, _) => "gpt-5",
            (ProviderKind::Google, AiTask::Embeddings) => "gemini-embedding-001",
            (ProviderKind::Google, _) => "gemini-2.5-flash",
            (ProviderKind::OpenRouter, AiTask::Embeddings) => "",
            (ProviderKind::OpenRouter, _) => "anthropic/claude-opus-5-5",
            (ProviderKind::Ollama, AiTask::Embeddings) => "nomic-embed-text",
            (ProviderKind::Ollama, _) => "llama3.2",
            (ProviderKind::Compatible, _) => "",
        }
    }
    /// Whether the provider has an embeddings endpoint.
    pub fn has_embeddings(self) -> bool {
        !matches!(self, ProviderKind::Anthropic | ProviderKind::OpenRouter)
    }
    /// Whether the provider has an `/audio/transcriptions` endpoint.
    pub fn has_transcription(self) -> bool {
        matches!(self, ProviderKind::OpenAi | ProviderKind::Compatible)
    }
}

/// An extra HTTP header sent with every request to a provider.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct HeaderPair {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AiProvider {
    pub id: i64,
    pub kind: ProviderKind,
    pub name: String,
    /// `None` uses the kind's default.
    pub base_url: Option<String>,
    pub headers: Vec<HeaderPair>,
    /// An API key is stored (encrypted; never sent back).
    pub has_key: bool,
    pub last_error: Option<String>,
    pub created_at: i64,
}

impl AiProvider {
    pub fn base(&self) -> String {
        self.base_url
            .clone()
            .filter(|u| !u.trim().is_empty())
            .or_else(|| self.kind.default_base_url().map(String::from))
            .unwrap_or_default()
            .trim_end_matches('/')
            .to_string()
    }
}

/// Create or update a provider. `api_key`: `None` keeps the stored key, an
/// empty string removes it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AiProviderInput {
    pub kind: ProviderKind,
    pub name: String,
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub headers: Vec<HeaderPair>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
}

/// What a provider reported when tested.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ProviderTest {
    pub ok: bool,
    pub message: String,
    pub models: Vec<String>,
}

// ── Tasks and models ────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum AiTask {
    Chat,
    Summary,
    Translation,
    Embeddings,
    /// Speech to text (episode transcripts).
    Transcription,
}

impl AiTask {
    pub const ALL: [AiTask; 5] = [
        AiTask::Chat,
        AiTask::Summary,
        AiTask::Translation,
        AiTask::Embeddings,
        AiTask::Transcription,
    ];
    pub fn label(self) -> &'static str {
        match self {
            AiTask::Chat => "Chat, shortcuts and tasks",
            AiTask::Summary => "Summaries",
            AiTask::Translation => "Translation",
            AiTask::Embeddings => "Embeddings (semantic search)",
            AiTask::Transcription => "Transcription (episodes without a transcript)",
        }
    }
}

/// A model on a provider. An empty model means "not set".
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(default)]
pub struct ModelRef {
    pub provider_id: Option<i64>,
    pub model: String,
}

impl ModelRef {
    pub fn is_set(&self) -> bool {
        self.provider_id.is_some() && !self.model.trim().is_empty()
    }
}

/// The model for each task. Summary and translation fall back to the chat
/// model when unset; embeddings and transcription have no fallback.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(default)]
pub struct AiModels {
    pub chat: ModelRef,
    pub summary: ModelRef,
    pub translation: ModelRef,
    pub embeddings: ModelRef,
    pub transcription: ModelRef,
}

impl AiModels {
    pub fn for_task(&self, task: AiTask) -> Option<&ModelRef> {
        let pick = match task {
            AiTask::Chat => &self.chat,
            AiTask::Summary => &self.summary,
            AiTask::Translation => &self.translation,
            AiTask::Embeddings => return Some(&self.embeddings).filter(|m| m.is_set()),
            AiTask::Transcription => return Some(&self.transcription).filter(|m| m.is_set()),
        };
        Some(pick)
            .filter(|m| m.is_set())
            .or(Some(&self.chat).filter(|m| m.is_set()))
    }
    pub fn get_mut(&mut self, task: AiTask) -> &mut ModelRef {
        match task {
            AiTask::Chat => &mut self.chat,
            AiTask::Summary => &mut self.summary,
            AiTask::Translation => &mut self.translation,
            AiTask::Embeddings => &mut self.embeddings,
            AiTask::Transcription => &mut self.transcription,
        }
    }
}

// ── Settings ────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum TranslationMode {
    /// The original with the translation underneath.
    #[default]
    Bilingual,
    TranslationOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum PanelStyle {
    #[default]
    Floating,
    Fixed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum TtsEngine {
    /// The browser's built-in voices (free, offline on most systems).
    #[default]
    Browser,
    /// An OpenAI-compatible `/audio/speech` endpoint on one of the providers.
    Provider,
    /// A local Piper binary and downloaded voices.
    Piper,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(default)]
pub struct TtsSettings {
    pub engine: TtsEngine,
    /// Browser voice name, provider voice (e.g. `alloy`) or Piper voice key
    /// (e.g. `en_US-lessac-medium`).
    pub voice: String,
    /// Provider engine: which provider and model (e.g. `gpt-4o-mini-tts`).
    pub provider: ModelRef,
    /// Ignored (kept so older saved settings still load). Which program runs
    /// is server configuration: the `PIPER_PATH` environment variable.
    pub piper_path: String,
}

impl Default for TtsSettings {
    fn default() -> Self {
        TtsSettings {
            engine: TtsEngine::Browser,
            voice: String::new(),
            provider: ModelRef::default(),
            piper_path: String::new(),
        }
    }
}

/// Where an AI shortcut appears.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(default)]
pub struct ShortcutTargets {
    /// Timeline and list context menus (the prompt gets the visible entries).
    pub list: bool,
    /// Reader toolbar and entry context menu (the prompt gets the entry).
    pub entry: bool,
}

impl Default for ShortcutTargets {
    fn default() -> Self {
        ShortcutTargets {
            list: false,
            entry: true,
        }
    }
}

/// A saved prompt, run from menus, `/name` in chat, or a hotkey.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(default)]
pub struct AiShortcut {
    /// Stable id (`builtin.*` for the bundled ones).
    pub id: String,
    pub name: String,
    pub prompt: String,
    /// One emoji or short symbol.
    pub icon: String,
    /// Key combination, e.g. `Alt+S` (empty = none).
    pub hotkey: String,
    pub targets: ShortcutTargets,
    pub enabled: bool,
}

impl Default for AiShortcut {
    fn default() -> Self {
        AiShortcut {
            id: String::new(),
            name: String::new(),
            prompt: String::new(),
            icon: "✦".into(),
            hotkey: String::new(),
            targets: ShortcutTargets::default(),
            enabled: true,
        }
    }
}

pub const SHORTCUT_SUMMARIZE_TIMELINE: &str = "builtin.summarize_timeline";
pub const SHORTCUT_RECOMMEND_FEEDS: &str = "builtin.recommend_feeds";

/// The shortcuts Lumen ships with.
pub fn default_shortcuts() -> Vec<AiShortcut> {
    vec![
        AiShortcut {
            id: SHORTCUT_SUMMARIZE_TIMELINE.into(),
            name: "Summarize timeline".into(),
            prompt: "Summarize the entries in this timeline. Group related stories, lead with what matters most, and link each point to its entry.".into(),
            icon: "≡".into(),
            targets: ShortcutTargets { list: true, entry: false },
            ..Default::default()
        },
        AiShortcut {
            id: SHORTCUT_RECOMMEND_FEEDS.into(),
            name: "Recommend feeds".into(),
            prompt: "Look at what I follow and recommend a few new feeds I'd likely enjoy. Explain each pick in one line and offer to subscribe.".into(),
            icon: "+".into(),
            targets: ShortcutTargets { list: true, entry: false },
            ..Default::default()
        },
        AiShortcut {
            id: "builtin.explain".into(),
            name: "Explain simply".into(),
            prompt: "Explain this article in plain words for someone new to the topic, then list the key terms.".into(),
            icon: "?".into(),
            ..Default::default()
        },
        AiShortcut {
            id: "builtin.key_points".into(),
            name: "Key points".into(),
            prompt: "List the key points of this article as short bullets, then one line on why it matters.".into(),
            icon: "•".into(),
            ..Default::default()
        },
    ]
}

/// AI settings (server-side, shared by every device).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(default)]
pub struct AiSettings {
    pub models: AiModels,
    /// Show a summary at the top of entries automatically. Folders and feeds
    /// can override it.
    pub auto_summary: bool,
    /// Translate entries into the output language automatically.
    pub auto_translate: bool,
    pub translation_mode: TranslationMode,
    /// BCP 47 tag (`en`, `ja`, `zh-CN`…). Empty = the browser's language.
    pub output_language: String,
    /// Added to every AI request (who you are, what you care about).
    pub personal_prompt: String,
    /// How "sort by AI relevance" ranks entries.
    pub timeline_ranking_prompt: String,
    pub shortcuts: Vec<AiShortcut>,
    pub panel_style: PanelStyle,
    /// Width of the fixed chat panel in px.
    pub panel_width: u32,
    pub show_launcher_button: bool,
    pub autoscroll_streaming: bool,
    /// Send the AI summary as the description to integrations that take one.
    pub summary_as_description: bool,
    /// Let chat use tools from connected MCP servers.
    pub mcp_enabled: bool,
    /// Embed new entries for semantic search (needs an embeddings model).
    pub semantic_index: bool,
    pub tts: TtsSettings,
}

pub const PERSONAL_PROMPT_MAX: usize = 1000;

impl Default for AiSettings {
    fn default() -> Self {
        AiSettings {
            models: AiModels::default(),
            auto_summary: false,
            auto_translate: false,
            translation_mode: TranslationMode::Bilingual,
            output_language: String::new(),
            personal_prompt: String::new(),
            timeline_ranking_prompt: String::new(),
            shortcuts: default_shortcuts(),
            panel_style: PanelStyle::Floating,
            panel_width: 384,
            show_launcher_button: true,
            autoscroll_streaming: true,
            summary_as_description: false,
            mcp_enabled: false,
            semantic_index: false,
            tts: TtsSettings::default(),
        }
    }
}

// ── Summaries and translations ──────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AiSummary {
    pub entry_id: i64,
    pub language: String,
    /// Sanitised HTML (rendered from the model's Markdown).
    pub html: String,
    pub model: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SummaryRequest {
    /// Output language; empty = the configured one.
    #[serde(default)]
    pub language: String,
    /// Ignore the cache and summarise again.
    #[serde(default)]
    pub refresh: bool,
    /// Opening an entry: return a cached summary, and only make a new one if
    /// auto-summary is on for the entry (otherwise answer 204).
    #[serde(default)]
    pub auto: bool,
}

/// Which parts of an entry to translate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum TranslateFields {
    /// Title and description (lists).
    #[default]
    Summary,
    /// Title and the full content (reader).
    Content,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TranslateRequest {
    pub entry_ids: Vec<i64>,
    #[serde(default)]
    pub fields: TranslateFields,
    #[serde(default)]
    pub language: String,
    /// Only translate entries where auto-translate is on (cached results are
    /// returned for every entry).
    #[serde(default)]
    pub auto: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct EntryTranslation {
    pub entry_id: i64,
    pub language: String,
    pub title: Option<String>,
    pub description: Option<String>,
    /// Sanitised HTML.
    pub content: Option<String>,
    /// The original with each translated block after it (sanitised HTML).
    #[serde(default)]
    pub bilingual: Option<String>,
    /// The entry is already in the target language; nothing was translated.
    #[serde(default)]
    pub same_language: bool,
}

/// Rank entries by relevance to the user.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RankRequest {
    pub entry_ids: Vec<i64>,
}

/// Token use for one provider, model and task.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UsageRow {
    pub provider: String,
    pub model: String,
    pub task: String,
    pub requests: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
}

// ── Chat ────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum ChatRole {
    User,
    Assistant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum MessageStatus {
    #[default]
    Done,
    Streaming,
    Stopped,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
}

/// A piece of a chat message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ChatPart {
    /// Markdown (assistant) or plain text (user).
    Text { text: String },
    /// A tool the assistant called, with its result once it has run.
    Tool {
        id: String,
        name: String,
        input: serde_json::Value,
        #[serde(default)]
        output: Option<String>,
        #[serde(default)]
        is_error: bool,
    },
    /// A file the user attached (stored server-side).
    Attachment {
        id: String,
        name: String,
        mime: String,
        size: u64,
    },
}

/// What the chat is about (the chips above the editor).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(default)]
pub struct ChatContext {
    pub entry_id: Option<i64>,
    pub feed_id: Option<i64>,
    pub folder_id: Option<i64>,
    pub view: Option<crate::ViewType>,
    pub unread_only: bool,
    /// Entries visible in the timeline (for "summarize timeline").
    pub entry_ids: Vec<i64>,
    pub mentions: Vec<Mention>,
}

impl ChatContext {
    pub fn is_empty(&self) -> bool {
        self == &ChatContext::default()
    }
}

/// An @-mention in a message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Mention {
    Entry {
        id: i64,
        label: String,
    },
    Feed {
        id: i64,
        label: String,
    },
    Folder {
        id: i64,
        label: String,
    },
    View {
        view: crate::ViewType,
    },
    /// A time range in ms since the epoch (from `today`, `last 7 days`…).
    Range {
        label: String,
        from: i64,
        to: i64,
    },
}

impl Mention {
    pub fn label(&self) -> String {
        match self {
            Mention::Entry { label, .. }
            | Mention::Feed { label, .. }
            | Mention::Folder { label, .. }
            | Mention::Range { label, .. } => label.clone(),
            Mention::View { view } => view.label().to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ChatMessage {
    pub id: i64,
    pub session_id: i64,
    pub role: ChatRole,
    pub parts: Vec<ChatPart>,
    #[serde(default)]
    pub context: ChatContext,
    /// Assistant text rendered to sanitised HTML.
    #[serde(default)]
    pub html: String,
    pub status: MessageStatus,
    pub error: Option<String>,
    pub model: Option<String>,
    pub provider: Option<String>,
    pub usage: Option<Usage>,
    pub duration_ms: Option<i64>,
    pub created_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum SessionKind {
    #[default]
    Chat,
    /// Reports written by a scheduled task.
    Task,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ChatSession {
    pub id: i64,
    pub title: String,
    pub kind: SessionKind,
    pub task_id: Option<i64>,
    /// Has replies the user hasn't opened.
    pub unread: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ChatThread {
    pub session: ChatSession,
    pub messages: Vec<ChatMessage>,
}

/// Send a message (or, with `edit_of`, replace one and everything after it).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(default)]
pub struct ChatInput {
    pub text: String,
    pub context: ChatContext,
    /// Ids returned by the attachment upload.
    pub attachments: Vec<String>,
    pub edit_of: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct NewChat {
    #[serde(default)]
    pub title: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UploadedFile {
    pub id: String,
    pub name: String,
    pub mime: String,
    pub size: u64,
}

// ── MCP ─────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "kebab-case")]
pub enum McpTransport {
    #[default]
    StreamableHttp,
    Sse,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct McpTool {
    pub name: String,
    pub description: String,
    pub input_schema: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct McpServer {
    pub id: i64,
    pub name: String,
    pub transport: McpTransport,
    pub url: String,
    pub enabled: bool,
    /// Header names only (values are encrypted and never sent back).
    pub header_names: Vec<String>,
    pub tools: Vec<McpTool>,
    pub resource_count: u32,
    pub prompt_count: u32,
    pub last_error: Option<String>,
    pub last_used_at: Option<i64>,
    pub connected_at: Option<i64>,
    /// Signed in with OAuth (tokens are stored, encrypted).
    #[serde(default)]
    pub signed_in: bool,
    pub created_at: i64,
}

/// Start signing in to an MCP server with OAuth.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct OauthStart {
    /// The address the browser reaches Lumen at (e.g. `http://localhost:8420`);
    /// the sign-in returns to `<origin>/api/ai/mcp/oauth/callback`.
    pub origin: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct OauthRedirect {
    /// Open this in a new window to sign in.
    pub authorize_url: String,
}

/// `headers`: `None` keeps the stored ones.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct McpServerInput {
    pub name: String,
    #[serde(default)]
    pub transport: McpTransport,
    pub url: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub headers: Option<Vec<HeaderPair>>,
}

fn yes() -> bool {
    true
}

/// Starting points for common MCP servers.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct McpPreset {
    pub id: &'static str,
    pub name: &'static str,
    pub url: &'static str,
    pub transport: McpTransport,
    /// What to put in the Authorization header, if anything.
    pub auth_hint: &'static str,
}

pub const MCP_PRESETS: &[McpPreset] = &[
    McpPreset {
        id: "github",
        name: "GitHub",
        url: "https://api.githubcopilot.com/mcp/",
        transport: McpTransport::StreamableHttp,
        auth_hint: "Authorization: Bearer <a GitHub personal access token>",
    },
    McpPreset {
        id: "linear",
        name: "Linear",
        url: "https://mcp.linear.app/mcp",
        transport: McpTransport::StreamableHttp,
        auth_hint: "Authorization: Bearer <a Linear API key>",
    },
    McpPreset {
        id: "notion",
        name: "Notion",
        url: "https://mcp.notion.com/mcp",
        transport: McpTransport::StreamableHttp,
        auth_hint: "Authorization: Bearer <a Notion integration token>",
    },
    McpPreset {
        id: "fabric",
        name: "Fabric",
        url: "https://api.fabric.so/mcp",
        transport: McpTransport::StreamableHttp,
        auth_hint: "Authorization: Bearer <a Fabric API key>",
    },
    McpPreset {
        id: "custom",
        name: "Custom",
        url: "",
        transport: McpTransport::StreamableHttp,
        auth_hint: "",
    },
];

// ── Scheduled tasks ─────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "every", rename_all = "snake_case")]
pub enum TaskSchedule {
    /// Once, at a time (ms since the epoch).
    Once { at: i64 },
    /// Every day at `minute` past midnight (local time of the server's TZ offset).
    Daily { minute: u32 },
    /// `weekday`: 0 = Monday … 6 = Sunday.
    Weekly { weekday: u32, minute: u32 },
    /// `day`: 1–28.
    Monthly { day: u32, minute: u32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    #[default]
    Scheduled,
    Paused,
    Completed,
}

pub const TASK_NAME_MAX: usize = 50;
pub const TASK_PROMPT_MAX: usize = 2000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AiTaskDef {
    pub id: i64,
    pub name: String,
    pub prompt: String,
    pub schedule: TaskSchedule,
    /// Minutes east of UTC used to interpret the schedule (the browser's offset
    /// when it was saved).
    pub tz_offset_min: i32,
    pub status: TaskStatus,
    /// Also send the report to these notification channels.
    pub channel_ids: Vec<i64>,
    pub next_run_at: Option<i64>,
    pub last_run_at: Option<i64>,
    pub last_error: Option<String>,
    /// The session holding this task's reports.
    pub session_id: Option<i64>,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AiTaskInput {
    pub name: String,
    pub prompt: String,
    pub schedule: TaskSchedule,
    #[serde(default)]
    pub tz_offset_min: i32,
    #[serde(default)]
    pub paused: bool,
    #[serde(default)]
    pub channel_ids: Vec<i64>,
}

// ── Semantic search ─────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SemanticStatus {
    pub model: Option<String>,
    pub indexed: i64,
    pub total: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SemanticHit {
    #[serde(flatten)]
    pub entry: crate::EntrySummary,
    pub score: f32,
}

// ── Speech ──────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PiperVoice {
    /// e.g. `en_US-lessac-medium`.
    pub key: String,
    pub language: String,
    pub quality: String,
    pub size_bytes: u64,
    pub installed: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_models_fall_back_to_chat() {
        let mut m = AiModels::default();
        assert!(m.for_task(AiTask::Summary).is_none());
        m.chat = ModelRef {
            provider_id: Some(1),
            model: "x".into(),
        };
        assert_eq!(m.for_task(AiTask::Summary).unwrap().model, "x");
        assert!(m.for_task(AiTask::Embeddings).is_none(), "no fallback");
        m.summary = ModelRef {
            provider_id: Some(2),
            model: "y".into(),
        };
        assert_eq!(m.for_task(AiTask::Summary).unwrap().provider_id, Some(2));
    }

    #[test]
    fn settings_round_trip_with_defaults() {
        let s: AiSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(s, AiSettings::default());
        assert!(
            s.shortcuts
                .iter()
                .any(|x| x.id == SHORTCUT_SUMMARIZE_TIMELINE)
        );
        let t = TaskSchedule::Weekly {
            weekday: 0,
            minute: 540,
        };
        let j = serde_json::to_string(&t).unwrap();
        assert_eq!(j, r#"{"every":"weekly","weekday":0,"minute":540}"#);
    }
}

// ── Highlights ──────────────────────────────────────────────────────────────

/// A highlighted passage with an optional note.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Highlight {
    pub id: i64,
    pub entry_id: i64,
    pub text: String,
    /// A few characters before and after the passage, to find it again.
    pub prefix: String,
    pub suffix: String,
    pub note: String,
    /// `yellow`, `green`, `blue`, `pink` or `purple`.
    pub color: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(default)]
pub struct HighlightInput {
    pub text: String,
    pub prefix: String,
    pub suffix: String,
    pub note: String,
    pub color: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(default)]
pub struct HighlightPatch {
    pub note: Option<String>,
    pub color: Option<String>,
}

pub const HIGHLIGHT_COLORS: [&str; 5] = ["yellow", "green", "blue", "pink", "purple"];
