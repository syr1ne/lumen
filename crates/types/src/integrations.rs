//! Integrations: send an entry to another service ("Save to Readwise"…).
//! The catalogue below drives both the server (which fields are secret,
//! what's required) and the settings forms in the UI.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputKind {
    Text,
    Url,
    /// Stored encrypted, never sent back.
    Secret,
    Number,
    Bool,
}

#[derive(Debug, Clone, Copy)]
pub struct FieldSpec {
    pub key: &'static str,
    pub label: &'static str,
    pub kind: InputKind,
    pub required: bool,
    pub placeholder: &'static str,
}

const fn f(
    key: &'static str,
    label: &'static str,
    kind: InputKind,
    required: bool,
    placeholder: &'static str,
) -> FieldSpec {
    FieldSpec {
        key,
        label,
        kind,
        required,
        placeholder,
    }
}

#[derive(Debug, Clone, Copy)]
pub struct IntegrationSpec {
    pub kind: &'static str,
    pub label: &'static str,
    pub category: &'static str,
    pub description: &'static str,
    /// Runs in the browser (opens a URL scheme) instead of on the server.
    pub client_side: bool,
    pub fields: &'static [FieldSpec],
}

use InputKind::*;

pub const READ_LATER: &str = "Read later & bookmarks";
pub const NOTES: &str = "Notes & research";
pub const MEDIA: &str = "Media & downloads";

pub static INTEGRATIONS: &[IntegrationSpec] = &[
    IntegrationSpec {
        kind: "readwise",
        label: "Readwise Reader",
        category: READ_LATER,
        client_side: false,
        description: "Save the article to Readwise Reader.",
        fields: &[f(
            "token",
            "Access token",
            Secret,
            true,
            "from readwise.io/access_token",
        )],
    },
    IntegrationSpec {
        kind: "instapaper",
        label: "Instapaper",
        category: READ_LATER,
        client_side: false,
        description: "Add the link to Instapaper.",
        fields: &[
            f("username", "Email or username", Text, true, ""),
            f("password", "Password (if you set one)", Secret, false, ""),
        ],
    },
    IntegrationSpec {
        kind: "wallabag",
        label: "wallabag",
        category: READ_LATER,
        client_side: false,
        description: "Save to a wallabag server (API client from Developer › Create a new client).",
        fields: &[
            f("url", "Server", Url, true, "https://app.wallabag.it"),
            f("client_id", "Client ID", Text, true, ""),
            f("client_secret", "Client secret", Secret, true, ""),
            f("username", "Username", Text, true, ""),
            f("password", "Password", Secret, true, ""),
        ],
    },
    IntegrationSpec {
        kind: "readeck",
        label: "Readeck",
        category: READ_LATER,
        client_side: false,
        description: "Bookmark the article in Readeck.",
        fields: &[
            f("url", "Server", Url, true, "https://readeck.example.com"),
            f("token", "API token", Secret, true, ""),
        ],
    },
    IntegrationSpec {
        kind: "linkding",
        label: "linkding",
        category: READ_LATER,
        client_side: false,
        description: "Bookmark the link in linkding.",
        fields: &[
            f("url", "Server", Url, true, "https://links.example.com"),
            f("token", "API token", Secret, true, ""),
            f("tags", "Tags (space separated)", Text, false, "lumen"),
        ],
    },
    IntegrationSpec {
        kind: "karakeep",
        label: "Karakeep (Hoarder)",
        category: READ_LATER,
        client_side: false,
        description: "Bookmark the link in Karakeep.",
        fields: &[
            f("url", "Server", Url, true, "https://karakeep.example.com"),
            f("token", "API key", Secret, true, ""),
        ],
    },
    IntegrationSpec {
        kind: "cubox",
        label: "Cubox",
        category: READ_LATER,
        client_side: false,
        description: "Save to Cubox; with Auto memo, selected text is saved as a memo.",
        fields: &[
            f(
                "api_url",
                "API link",
                Secret,
                true,
                "https://cubox.pro/c/api/save/…",
            ),
            f("folder", "Folder", Text, false, ""),
            f("auto_memo", "Auto memo from selected text", Bool, false, ""),
        ],
    },
    IntegrationSpec {
        kind: "obsidian",
        label: "Obsidian",
        category: NOTES,
        client_side: true,
        description: "Create a note in your vault with the article as Markdown (opens Obsidian on this device).",
        fields: &[
            f("vault", "Vault name", Text, true, "My vault"),
            f("folder", "Folder in the vault", Text, false, "Clippings"),
        ],
    },
    IntegrationSpec {
        kind: "notion",
        label: "Notion",
        category: NOTES,
        client_side: false,
        description: "Add a page to a Notion database (share the database with your integration first).",
        fields: &[
            f(
                "token",
                "Internal integration secret",
                Secret,
                true,
                "ntn_…",
            ),
            f("database_id", "Database", Text, true, ""),
            f("title_property", "Title property", Text, false, "Name"),
            f("url_property", "URL property", Text, false, ""),
        ],
    },
    IntegrationSpec {
        kind: "outline",
        label: "Outline",
        category: NOTES,
        client_side: false,
        description: "Create a document in an Outline collection.",
        fields: &[
            f("url", "Server", Url, true, "https://app.getoutline.com"),
            f("token", "API key", Secret, true, ""),
            f("collection", "Collection ID or URL ID", Text, true, ""),
        ],
    },
    IntegrationSpec {
        kind: "zotero",
        label: "Zotero",
        category: NOTES,
        client_side: false,
        description: "Add the article to your Zotero library as a web page.",
        fields: &[
            f(
                "user_id",
                "User ID",
                Text,
                true,
                "from zotero.org/settings/keys",
            ),
            f("token", "API key", Secret, true, ""),
        ],
    },
    IntegrationSpec {
        kind: "eagle",
        label: "Eagle",
        category: MEDIA,
        client_side: false,
        description: "Send the entry's images and videos to Eagle (Lumen and Eagle on the same computer).",
        fields: &[f("url", "Eagle API", Url, false, "http://localhost:41595")],
    },
    IntegrationSpec {
        kind: "qbittorrent",
        label: "qBittorrent",
        category: MEDIA,
        client_side: false,
        description: "Download every torrent and magnet link in the entry.",
        fields: &[
            f("url", "WebUI address", Url, true, "http://localhost:8080"),
            f("username", "Username", Text, false, "admin"),
            f("password", "Password", Secret, false, ""),
        ],
    },
    IntegrationSpec {
        kind: "transmission",
        label: "Transmission",
        category: MEDIA,
        client_side: false,
        description: "Download every torrent and magnet link in the entry.",
        fields: &[
            f(
                "url",
                "RPC address",
                Url,
                true,
                "http://localhost:9091/transmission/rpc",
            ),
            f("username", "Username", Text, false, ""),
            f("password", "Password", Secret, false, ""),
        ],
    },
];

pub fn integration_spec(kind: &str) -> Option<&'static IntegrationSpec> {
    INTEGRATIONS.iter().find(|i| i.kind == kind)
}

/// An integration's settings as the API shows them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct IntegrationState {
    pub kind: String,
    pub enabled: bool,
    /// Non-secret fields.
    pub config: BTreeMap<String, serde_json::Value>,
    /// Secret fields that have a stored value.
    pub secrets_set: Vec<String>,
    /// Every required field has a value.
    pub configured: bool,
}

/// Update an integration. `secrets`: a value replaces, `""` clears, absent keeps.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct IntegrationInput {
    pub enabled: bool,
    #[serde(default)]
    pub config: BTreeMap<String, serde_json::Value>,
    #[serde(default)]
    pub secrets: BTreeMap<String, String>,
}

/// Result of saving an entry somewhere.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SaveResult {
    pub message: String,
    /// Link to the saved item, when the service returns one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view_url: Option<String>,
    /// For browser-side integrations: the URL to open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_url: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SaveRequest {
    /// Text selected in the reader (Cubox memos, highlights).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection: Option<String>,
}

// ── Custom integrations ─────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum CustomKind {
    /// An HTTP request sent by the server.
    #[default]
    Http,
    /// A URL opened by the browser / OS (`obsidian://…`, `things://…`).
    UrlScheme,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(default)]
pub struct CustomTemplate {
    /// GET, POST, PUT, PATCH or DELETE (HTTP).
    pub method: String,
    /// URL template (HTTP) or the URL scheme template.
    pub url: String,
    /// Header name → value template (HTTP).
    pub headers: Vec<(String, String)>,
    /// Body template (HTTP), e.g. JSON with placeholders.
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CustomIntegration {
    pub id: i64,
    pub name: String,
    /// One of Lumen's icon names (`bookmark`, `send`…).
    pub icon: Option<String>,
    pub kind: CustomKind,
    pub template: CustomTemplate,
    pub enabled: bool,
    pub created_at: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CustomIntegrationInput {
    pub name: String,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub kind: CustomKind,
    #[serde(default)]
    pub template: CustomTemplate,
    #[serde(default = "yes")]
    pub enabled: bool,
}

fn yes() -> bool {
    true
}

/// A custom integration rendered for one entry (preview, or what to open).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RenderedRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

/// Placeholders available in custom templates.
pub const PLACEHOLDERS: &[(&str, &str)] = &[
    ("[title]", "Entry title"),
    ("[url]", "Link to the article"),
    ("[description]", "Short description"),
    ("[content_html]", "Body as HTML"),
    ("[content_markdown]", "Body as Markdown"),
    ("[summary]", "AI summary (when there is one)"),
    ("[author]", "Author"),
    ("[published_at]", "Publication date (ISO 8601)"),
    ("[feed_title]", "Feed name"),
    ("[feed_url]", "Feed address"),
    ("[folder_path]", "Folders, e.g. Tech/Rust"),
    ("[tags]", "Categories, comma separated"),
    ("[entry_id]", "Lumen's entry id"),
    ("[selection]", "Text selected in the reader"),
];

/// Export / import of all integration settings.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct IntegrationsExport {
    pub version: u32,
    pub integrations: BTreeMap<String, IntegrationInput>,
    pub custom: Vec<CustomIntegrationInput>,
}
