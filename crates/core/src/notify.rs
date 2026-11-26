//! Delivering notifications. Every notification is stored (the in-app list)
//! and broadcast to open clients over SSE; enabled channels (ntfy, Gotify,
//! Telegram, webhooks, Web Push) receive it too.

use std::time::Duration;

use lumen_db::{
    channels::{Channel, ChannelInput, ChannelKind, SecretChange},
    rules::Notification,
};
use reqwest::header;

use crate::{
    Engine, EngineError, EngineResult,
    webpush::{self, Subscription, Vapid},
};

const VAPID_KEY: &str = "vapid";
const TIMEOUT: Duration = Duration::from_secs(15);

/// What a channel delivers.
#[derive(Debug, Clone)]
pub struct Message {
    pub title: String,
    pub body: Option<String>,
    /// The article (for phone apps and chats).
    pub link: Option<String>,
    /// The entry inside Lumen (for browser push).
    pub app_path: Option<String>,
    pub tag: String,
}

fn validate(c: &ChannelInput) -> EngineResult<()> {
    let bad = |m: &str| Err(EngineError::Invalid(m.into()));
    if c.name.trim().is_empty() {
        return bad("give the channel a name");
    }
    let http = |u: &Option<String>| {
        u.as_deref().is_none_or(|u| {
            url::Url::parse(u)
                .map(|p| matches!(p.scheme(), "http" | "https"))
                .unwrap_or(false)
        })
    };
    if !http(&c.config.url) {
        return bad("the server address must be an http(s) URL");
    }
    match c.kind {
        ChannelKind::Ntfy
            if c.config
                .topic
                .as_deref()
                .is_none_or(|t| t.trim().is_empty()) =>
        {
            bad("ntfy needs a topic")
        }
        ChannelKind::Gotify if c.config.url.is_none() => bad("Gotify needs its server address"),
        ChannelKind::Telegram
            if c.config
                .chat_id
                .as_deref()
                .is_none_or(|t| t.trim().is_empty()) =>
        {
            bad("Telegram needs a chat id")
        }
        ChannelKind::Webhook if c.config.url.is_none() => bad("a webhook needs a URL"),
        ChannelKind::Email => {
            let set = |v: &Option<String>| v.as_deref().is_some_and(|x| !x.trim().is_empty());
            if !set(&c.config.smtp_host) || !set(&c.config.from) || !set(&c.config.to) {
                return bad("e-mail needs the SMTP server, a sender and a recipient");
            }
            for a in [&c.config.from, &c.config.to].into_iter().flatten() {
                if a.trim().parse::<lettre::Address>().is_err() {
                    return bad("that isn't a valid e-mail address");
                }
            }
            let host = c.config.smtp_host.as_deref().unwrap_or("").trim();
            let local = matches!(host, "localhost" | "127.0.0.1" | "::1");
            if c.config.smtp_port == Some(25) && !local {
                return bad("plain SMTP (port 25) is only allowed to localhost; use 465 or 587");
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Send a message by e-mail (plain text; `body` may be long, e.g. a report).
async fn send_email(c: &Channel, m: &Message, password: Option<&str>) -> Result<(), String> {
    use lettre::{
        AsyncSmtpTransport, AsyncTransport, Tokio1Executor, message::header::ContentType,
        transport::smtp::authentication::Credentials,
    };
    let cfg = &c.config;
    let host = cfg.smtp_host.as_deref().unwrap_or("").trim();
    let port = cfg.smtp_port.unwrap_or(587);
    let mut body = m.body.clone().unwrap_or_default();
    if let Some(l) = &m.link {
        body.push_str(&format!("\n\n{l}"));
    }
    let email = lettre::Message::builder()
        .from(
            cfg.from
                .as_deref()
                .unwrap_or("")
                .trim()
                .parse()
                .map_err(|e| format!("sender: {e}"))?,
        )
        .to(cfg
            .to
            .as_deref()
            .unwrap_or("")
            .trim()
            .parse()
            .map_err(|e| format!("recipient: {e}"))?)
        .subject(m.title.replace(['\r', '\n'], " "))
        .header(ContentType::TEXT_PLAIN)
        .body(body)
        .map_err(|e| e.to_string())?;
    crate::net::resolve_host(host, port).await?;
    let builder = match port {
        465 => AsyncSmtpTransport::<Tokio1Executor>::relay(host),
        25 => Ok(AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(
            host,
        )),
        _ => AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(host),
    }
    .map_err(|e| format!("SMTP setup failed: {e}"))?
    .port(port)
    .timeout(Some(TIMEOUT));
    let builder = match (
        cfg.username.as_deref().filter(|u| !u.trim().is_empty()),
        password,
    ) {
        (Some(u), Some(p)) => builder.credentials(Credentials::new(u.trim().into(), p.into())),
        _ => builder,
    };
    builder
        .build()
        .send(email)
        .await
        .map(|_| ())
        .map_err(|e| format!("couldn't send the e-mail: {e}"))
}

impl Engine {
    /// Send a message to some channels (scheduled AI task reports).
    pub(crate) async fn send_to_channels(&self, uid: i64, ids: &[i64], m: Message) {
        let ids = self
            .db()
            .owned_ids("notification_channels", ids, uid)
            .await
            .unwrap_or_default();
        for id in &ids {
            let Ok(c) = self.db().channel(*id).await else {
                continue;
            };
            if !c.enabled {
                continue;
            }
            let r = self.send_to(&c, &m).await;
            if let Err(e) = &r {
                tracing::info!(channel = %c.name, error = %e, "report not delivered");
            }
            let _ = self
                .db()
                .record_channel_result(c.id, r.err().as_deref())
                .await;
        }
    }

    pub fn seal(&self, plain: &str) -> Vec<u8> {
        self.0.secrets.seal(plain)
    }

    pub fn unseal(&self, data: &[u8]) -> Option<String> {
        self.0.secrets.open(data)
    }

    /// The server's VAPID key pair, created on first use.
    pub async fn vapid(&self) -> EngineResult<Vapid> {
        if let Some(v) = self
            .db()
            .secret(VAPID_KEY)
            .await?
            .and_then(|b| self.unseal(&b))
            .and_then(|k| Vapid::from_private(&k))
        {
            return Ok(v);
        }
        let v = Vapid::generate();
        self.db()
            .set_secret(VAPID_KEY, &self.seal(&v.private_b64()))
            .await?;
        Ok(v)
    }

    pub async fn create_channel(&self, uid: i64, c: &ChannelInput) -> EngineResult<Channel> {
        validate(c)?;
        if c.kind == ChannelKind::WebPush {
            let sub = c.secret.as_deref().unwrap_or("");
            serde_json::from_str::<Subscription>(sub)
                .map_err(|_| EngineError::Invalid("missing or invalid push subscription".into()))?;
        }
        let secret = c
            .secret
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(|s| self.seal(s));
        Ok(self.db().create_channel(uid, c, secret).await?)
    }

    pub async fn update_channel(
        &self,
        uid: i64,
        id: i64,
        c: &ChannelInput,
    ) -> EngineResult<Channel> {
        self.db().owns("notification_channels", id, uid).await?;
        validate(c)?;
        let change = match c.secret.as_deref() {
            None => SecretChange::Keep,
            Some("") => SecretChange::Clear,
            Some(s) => SecretChange::Set(self.seal(s)),
        };
        Ok(self.db().update_channel(id, c, change).await?)
    }

    async fn message_for(&self, n: &Notification) -> Message {
        let link = match n.entry_id {
            Some(id) => self.db().entry(id).await.ok().and_then(|e| e.url),
            None => None,
        };
        Message {
            title: n.title.clone(),
            body: n.body.clone(),
            link,
            app_path: n.entry_id.map(|id| format!("/entry/{id}")),
            tag: format!("lumen-{}", n.entry_id.unwrap_or(n.id)),
        }
    }

    /// Send a stored notification to every enabled channel. Failures are
    /// recorded on the channel, never fatal.
    pub(crate) async fn dispatch_notification(&self, uid: Option<i64>, n: &Notification) {
        let Some(uid) = uid else { return };
        let channels = match self.db().channels(uid).await {
            Ok(c) => c,
            Err(e) => {
                tracing::warn!(error = %e, "could not load notification channels");
                return;
            }
        };
        if channels.iter().all(|c| !c.enabled) {
            return;
        }
        let msg = self.message_for(n).await;
        for c in channels.into_iter().filter(|c| c.enabled) {
            let engine = self.clone();
            let msg = msg.clone();
            tokio::spawn(async move {
                let r = engine.send_to(&c, &msg).await;
                if let Err(e) = &r {
                    tracing::info!(channel = %c.name, error = %e, "notification not delivered");
                }
                let _ = engine
                    .db()
                    .record_channel_result(c.id, r.err().as_deref())
                    .await;
            });
        }
    }

    /// Send a test message through one channel; returns the error text.
    pub async fn test_channel(&self, id: i64) -> EngineResult<()> {
        let c = self.db().channel(id).await?;
        let msg = Message {
            title: "Lumen test notification".into(),
            body: Some("If you can read this, the channel works.".into()),
            link: None,
            app_path: Some("/".into()),
            tag: "lumen-test".into(),
        };
        let r = self.send_to(&c, &msg).await;
        self.db()
            .record_channel_result(c.id, r.as_ref().err().map(String::as_str))
            .await?;
        r.map_err(EngineError::Invalid)
    }

    async fn send_to(&self, c: &Channel, m: &Message) -> Result<(), String> {
        let secret = match self
            .db()
            .channel_secret(c.id)
            .await
            .map_err(|e| e.to_string())?
        {
            Some(b) => Some(
                self.unseal(&b)
                    .ok_or("the stored secret can't be decrypted (was secret.key replaced?)")?,
            ),
            None => None,
        };
        if c.kind == ChannelKind::Email {
            return send_email(c, m, secret.as_deref()).await;
        }
        let (_, client) = self.media_client().await.map_err(|e| e.to_string())?;
        let text = m.body.clone().unwrap_or_default();
        let req = match c.kind {
            ChannelKind::Email => unreachable!("handled above"),
            ChannelKind::Ntfy => {
                let server = c
                    .config
                    .url
                    .as_deref()
                    .unwrap_or("https://ntfy.sh")
                    .trim_end_matches('/');
                let topic = c.config.topic.as_deref().unwrap_or_default();
                let mut r = client
                    .post(format!("{server}/{topic}"))
                    .header("Title", m.title.replace(['\r', '\n'], " "))
                    .header("Tags", "newspaper")
                    .body(if text.is_empty() {
                        m.title.clone()
                    } else {
                        text.clone()
                    });
                if let Some(p) = c.config.priority {
                    r = r.header("Priority", p.clamp(1, 5).to_string());
                }
                if let Some(l) = &m.link {
                    r = r.header("Click", l);
                }
                if let Some(t) = &secret {
                    r = r.bearer_auth(t);
                }
                r
            }
            ChannelKind::Gotify => {
                let server = c
                    .config
                    .url
                    .as_deref()
                    .unwrap_or_default()
                    .trim_end_matches('/');
                let mut body = serde_json::json!({
                    "title": m.title,
                    "message": if text.is_empty() { m.link.clone().unwrap_or_default() } else { text.clone() },
                    "priority": c.config.priority.unwrap_or(5),
                });
                if let Some(l) = &m.link {
                    body["extras"] =
                        serde_json::json!({ "client::notification": { "click": { "url": l } } });
                }
                client
                    .post(format!("{server}/message"))
                    .header("X-Gotify-Key", secret.clone().unwrap_or_default())
                    .json(&body)
            }
            ChannelKind::Telegram => {
                let base = c
                    .config
                    .url
                    .as_deref()
                    .unwrap_or("https://api.telegram.org")
                    .trim_end_matches('/');
                let token = secret.clone().ok_or("Telegram needs a bot token")?;
                let mut msg = m.title.clone();
                if !text.is_empty() {
                    msg.push_str(&format!("\n{text}"));
                }
                if let Some(l) = &m.link {
                    msg.push_str(&format!("\n{l}"));
                }
                client
                    .post(format!("{base}/bot{token}/sendMessage"))
                    .json(&serde_json::json!({ "chat_id": c.config.chat_id, "text": msg }))
            }
            ChannelKind::Webhook => {
                let mut r = client
                    .post(c.config.url.as_deref().unwrap_or_default())
                    .json(&serde_json::json!({
                        "title": m.title, "body": m.body, "url": m.link, "source": "lumen",
                    }));
                if let Some(t) = &secret {
                    r = r.header("X-Lumen-Secret", t);
                }
                r
            }
            ChannelKind::WebPush => {
                let sub: Subscription = serde_json::from_str(secret.as_deref().unwrap_or(""))
                    .map_err(|_| "this browser's subscription is missing; turn push on again")?;
                let payload = serde_json::json!({
                    "title": m.title, "body": m.body, "url": m.app_path, "tag": m.tag,
                })
                .to_string();
                let body = webpush::encrypt(&sub.keys, payload.as_bytes())?;
                let vapid = self.vapid().await.map_err(|e| e.to_string())?;
                let subject = std::env::var("LUMEN_VAPID_SUBJECT")
                    .unwrap_or_else(|_| "mailto:lumen@localhost".into());
                let auth =
                    vapid.authorization(&sub.endpoint, &subject, lumen_db::now_ms() / 1000)?;
                client
                    .post(&sub.endpoint)
                    .header(header::AUTHORIZATION, auth)
                    .header(header::CONTENT_ENCODING, "aes128gcm")
                    .header(header::CONTENT_TYPE, "application/octet-stream")
                    .header("TTL", "86400")
                    .header("Urgency", "normal")
                    .body(body)
            }
        };
        let resp = req
            .timeout(TIMEOUT)
            .send()
            .await
            .map_err(|e| format!("couldn't reach the server: {e}"))?;
        let status = resp.status();
        if status.is_success() {
            return Ok(());
        }
        if c.kind == ChannelKind::WebPush && (status.as_u16() == 404 || status.as_u16() == 410) {
            // The browser unsubscribed: stop trying.
            let input = ChannelInput {
                kind: c.kind,
                name: c.name.clone(),
                enabled: false,
                config: c.config.clone(),
                secret: None,
            };
            let _ = self
                .db()
                .update_channel(c.id, &input, SecretChange::Keep)
                .await;
            return Err("this browser's push subscription expired; turn push on again".into());
        }
        let detail = crate::net::text_limited(resp, 64 * 1024)
            .await
            .unwrap_or_default();
        Err(format!(
            "the server answered {status}: {}",
            detail.chars().take(200).collect::<String>()
        ))
    }
}
