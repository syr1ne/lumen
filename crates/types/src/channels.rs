//! Notification channels: where rule notifications are delivered besides the
//! app itself.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum ChannelKind {
    /// Browser push (Web Push with VAPID), one channel per device.
    WebPush,
    /// ntfy.sh or a self-hosted ntfy server.
    Ntfy,
    Gotify,
    Telegram,
    /// POST a small JSON document to any URL.
    Webhook,
    /// E-mail through your own SMTP server.
    Email,
}

impl ChannelKind {
    pub const ALL: [ChannelKind; 6] = [
        ChannelKind::WebPush,
        ChannelKind::Ntfy,
        ChannelKind::Gotify,
        ChannelKind::Telegram,
        ChannelKind::Webhook,
        ChannelKind::Email,
    ];
    pub fn label(self) -> &'static str {
        match self {
            ChannelKind::WebPush => "This browser (push)",
            ChannelKind::Ntfy => "ntfy",
            ChannelKind::Gotify => "Gotify",
            ChannelKind::Telegram => "Telegram",
            ChannelKind::Webhook => "Webhook",
            ChannelKind::Email => "E-mail (SMTP)",
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            ChannelKind::WebPush => "web_push",
            ChannelKind::Ntfy => "ntfy",
            ChannelKind::Gotify => "gotify",
            ChannelKind::Telegram => "telegram",
            ChannelKind::Webhook => "webhook",
            ChannelKind::Email => "email",
        }
    }
    /// What the secret field holds (shown as its label), if anything.
    pub fn secret_label(self) -> Option<&'static str> {
        match self {
            ChannelKind::WebPush => None,
            ChannelKind::Ntfy => Some("Access token (optional)"),
            ChannelKind::Gotify => Some("Application token"),
            ChannelKind::Telegram => Some("Bot token"),
            ChannelKind::Webhook => Some("Secret header value (optional)"),
            ChannelKind::Email => Some("SMTP password"),
        }
    }
}

/// Non-secret settings. Which fields matter depends on the kind.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(default)]
pub struct ChannelConfig {
    /// ntfy server (default `https://ntfy.sh`), Gotify server, webhook URL,
    /// or a Telegram API base (default `https://api.telegram.org`).
    pub url: Option<String>,
    /// ntfy topic.
    pub topic: Option<String>,
    /// Telegram chat id.
    pub chat_id: Option<String>,
    /// ntfy (1–5) / Gotify (0–10) priority.
    pub priority: Option<i64>,
    /// E-mail: SMTP server name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub smtp_host: Option<String>,
    /// E-mail: port (465 = TLS, 587 = STARTTLS, 25 = plain to localhost only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub smtp_port: Option<u16>,
    /// E-mail: SMTP user name (often the address).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    /// E-mail: sender address.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// E-mail: recipient address.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Channel {
    pub id: i64,
    pub kind: ChannelKind,
    pub name: String,
    pub enabled: bool,
    pub config: ChannelConfig,
    /// A secret is stored (it is never sent back).
    pub has_secret: bool,
    pub last_sent_at: Option<i64>,
    pub last_error: Option<String>,
    pub created_at: i64,
}

/// Create or update a channel. `secret`: `None` keeps the stored one, an
/// empty string removes it. For Web Push it is the browser's subscription JSON.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ChannelInput {
    pub kind: ChannelKind,
    pub name: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub config: ChannelConfig,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret: Option<String>,
}

fn yes() -> bool {
    true
}
