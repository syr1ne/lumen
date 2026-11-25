//! AI features. Every model call goes to a provider the user configured
//! (their own key, or a local Ollama); nothing is proxied through anyone else.

pub mod chat;
pub mod llm;
pub mod mcp;
pub mod mcp_oauth;
pub mod reading;
pub mod semantic;
pub mod speech;
pub mod tasks;
pub mod tools;

use std::sync::OnceLock;

use lumen_db::{
    ai::{AiProvider, AiProviderInput, AiSettings},
    channels::SecretChange,
};
use lumen_types::{AiTask, ModelRef, ProviderKind, ProviderTest, Usage};

pub use llm::{Llm, LlmError};

use crate::{Engine, EngineError, EngineResult};

fn http() -> reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(llm::build_client).clone()
}

fn invalid(m: impl Into<String>) -> EngineError {
    EngineError::Invalid(m.into())
}

impl From<LlmError> for EngineError {
    fn from(e: LlmError) -> Self {
        EngineError::Invalid(e.to_string())
    }
}

fn validate(p: &AiProviderInput) -> EngineResult<()> {
    if p.name.trim().is_empty() {
        return Err(invalid("give the provider a name"));
    }
    if let Some(u) = p.base_url.as_deref().filter(|u| !u.trim().is_empty()) {
        let ok = url::Url::parse(u.trim())
            .map(|x| matches!(x.scheme(), "http" | "https"))
            .unwrap_or(false);
        if !ok {
            return Err(invalid("the API address must be an http(s) URL"));
        }
    } else if p.kind == ProviderKind::Compatible {
        return Err(invalid(
            "an OpenAI-compatible provider needs its API address",
        ));
    }
    for h in &p.headers {
        let n = h.name.trim();
        if !n.is_empty()
            && (reqwest::header::HeaderName::from_bytes(n.as_bytes()).is_err()
                || reqwest::header::HeaderValue::from_str(h.value.trim()).is_err())
        {
            return Err(invalid(format!("“{n}” isn't a valid HTTP header")));
        }
    }
    Ok(())
}

/// Render model Markdown as sanitised HTML.
pub fn markdown_html(md: &str) -> String {
    use pulldown_cmark::{Options, Parser, html};
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    opts.insert(Options::ENABLE_TASKLISTS);
    let mut out = String::new();
    html::push_html(&mut out, Parser::new_ext(md, opts));
    crate::sanitize::sanitize_html(&out, None)
}

/// Detect the language of a text (ISO 639-1 where there is one).
pub fn detect_language(text: &str) -> Option<&'static str> {
    let info = whatlang::detect(text)?;
    if !info.is_reliable() && info.confidence() < 0.1 {
        return None;
    }
    Some(iso639_1(info.lang()))
}

fn iso639_1(l: whatlang::Lang) -> &'static str {
    use whatlang::Lang::*;
    match l {
        Eng => "en",
        Cmn => "zh",
        Spa => "es",
        Fra => "fr",
        Deu => "de",
        Jpn => "ja",
        Kor => "ko",
        Rus => "ru",
        Por => "pt",
        Ita => "it",
        Nld => "nl",
        Swe => "sv",
        Dan => "da",
        Nob => "no",
        Fin => "fi",
        Pol => "pl",
        Ces => "cs",
        Slk => "sk",
        Ukr => "uk",
        Tur => "tr",
        Ara => "ar",
        Heb => "he",
        Hin => "hi",
        Ben => "bn",
        Tha => "th",
        Vie => "vi",
        Ind => "id",
        Ell => "el",
        Hun => "hu",
        Ron => "ro",
        Bul => "bg",
        Hrv => "hr",
        Srp => "sr",
        Slv => "sl",
        Lit => "lt",
        Lav => "lv",
        Est => "et",
        Pes => "fa",
        Urd => "ur",
        Tam => "ta",
        Tel => "te",
        Mar => "mr",
        Cat => "ca",
        other => other.code(),
    }
}

/// `zh-CN` → `zh`: the part language detection can compare.
pub fn base_language(tag: &str) -> String {
    tag.split(['-', '_'])
        .next()
        .unwrap_or(tag)
        .to_ascii_lowercase()
}

/// A human name for a BCP 47 tag, for prompts.
pub fn language_name(tag: &str) -> String {
    let name = match tag.to_ascii_lowercase().as_str() {
        "zh-cn" | "zh-hans" => "Simplified Chinese",
        "zh-tw" | "zh-hant" | "zh-hk" => "Traditional Chinese",
        _ => match base_language(tag).as_str() {
            "en" => "English",
            "zh" => "Chinese",
            "ja" => "Japanese",
            "ko" => "Korean",
            "es" => "Spanish",
            "fr" => "French",
            "de" => "German",
            "it" => "Italian",
            "pt" => "Portuguese",
            "ru" => "Russian",
            "nl" => "Dutch",
            "pl" => "Polish",
            "tr" => "Turkish",
            "ar" => "Arabic",
            "he" => "Hebrew",
            "hi" => "Hindi",
            "uk" => "Ukrainian",
            "sv" => "Swedish",
            "da" => "Danish",
            "no" | "nb" => "Norwegian",
            "fi" => "Finnish",
            "cs" => "Czech",
            "el" => "Greek",
            "hu" => "Hungarian",
            "ro" => "Romanian",
            "vi" => "Vietnamese",
            "th" => "Thai",
            "id" => "Indonesian",
            "fa" => "Persian",
            _ => return tag.to_string(),
        },
    };
    name.to_string()
}

impl Engine {
    pub async fn ai_settings(&self, uid: i64) -> EngineResult<AiSettings> {
        Ok(self.db().user_settings(uid).await?)
    }

    pub async fn save_ai_settings(&self, uid: i64, mut s: AiSettings) -> EngineResult<AiSettings> {
        if s.personal_prompt.chars().count() > lumen_types::PERSONAL_PROMPT_MAX {
            return Err(invalid(format!(
                "the personal prompt is limited to {} characters",
                lumen_types::PERSONAL_PROMPT_MAX
            )));
        }
        s.panel_width = s.panel_width.clamp(280, 800);
        // Models may only point at this user's providers.
        let mine: std::collections::HashSet<i64> = self
            .db()
            .ai_providers(uid)
            .await?
            .iter()
            .map(|p| p.id)
            .collect();
        for t in AiTask::ALL {
            let m = s.models.get_mut(t);
            if m.provider_id.is_some_and(|id| !mine.contains(&id)) {
                *m = ModelRef::default();
            }
        }
        if s.tts
            .provider
            .provider_id
            .is_some_and(|id| !mine.contains(&id))
        {
            s.tts.provider = ModelRef::default();
        }
        let before = self.ai_settings(uid).await?;
        if before.output_language != s.output_language {
            self.db().clear_ai_translations(uid).await?;
        }
        let mut ids = std::collections::HashSet::new();
        for sc in &mut s.shortcuts {
            if sc.id.trim().is_empty() {
                sc.id = format!("s{}", crate::secrets::random_token(6));
            }
            if !ids.insert(sc.id.clone()) {
                return Err(invalid("two shortcuts share an id"));
            }
            if sc.name.trim().is_empty() || sc.prompt.trim().is_empty() {
                return Err(invalid("every shortcut needs a name and a prompt"));
            }
        }
        self.db().save_user_settings(uid, &s).await?;
        self.emit_to(Some(uid), lumen_types::Event::AiChanged);
        Ok(s)
    }

    pub async fn create_ai_provider(
        &self,
        uid: i64,
        p: &AiProviderInput,
    ) -> EngineResult<AiProvider> {
        validate(p)?;
        let key = p
            .api_key
            .as_deref()
            .map(str::trim)
            .filter(|k| !k.is_empty())
            .map(|k| self.seal(k));
        let created = self.db().create_ai_provider(uid, p, key).await?;
        // The first provider becomes the chat model's provider.
        let mut s = self.ai_settings(uid).await?;
        if s.models.chat.provider_id.is_none() {
            s.models.chat = ModelRef {
                provider_id: Some(created.id),
                model: p.kind.suggested_model(AiTask::Chat).to_string(),
            };
            if p.kind.has_embeddings() && s.models.embeddings.provider_id.is_none() {
                s.models.embeddings = ModelRef {
                    provider_id: Some(created.id),
                    model: p.kind.suggested_model(AiTask::Embeddings).to_string(),
                };
            }
            self.db().save_user_settings(uid, &s).await?;
        }
        self.emit_to(Some(uid), lumen_types::Event::AiChanged);
        Ok(created)
    }

    /// Update one of `uid`'s providers.
    pub async fn update_ai_provider(
        &self,
        uid: i64,
        id: i64,
        p: &AiProviderInput,
    ) -> EngineResult<AiProvider> {
        self.db().owns("ai_providers", id, uid).await?;
        validate(p)?;
        let change = match p.api_key.as_deref().map(str::trim) {
            None => SecretChange::Keep,
            Some("") => SecretChange::Clear,
            Some(k) => SecretChange::Set(self.seal(k)),
        };
        let out = self.db().update_ai_provider(id, p, change).await?;
        self.emit_to(Some(uid), lumen_types::Event::AiChanged);
        Ok(out)
    }

    pub async fn delete_ai_provider(&self, uid: i64, id: i64) -> EngineResult<()> {
        self.db().owns("ai_providers", id, uid).await?;
        self.db().delete_ai_provider(id).await?;
        let mut s = self.ai_settings(uid).await?;
        let mut changed = false;
        for t in AiTask::ALL {
            let m = s.models.get_mut(t);
            if m.provider_id == Some(id) {
                *m = ModelRef::default();
                changed = true;
            }
        }
        if s.tts.provider.provider_id == Some(id) {
            s.tts.provider = ModelRef::default();
            changed = true;
        }
        if changed {
            self.db().save_user_settings(uid, &s).await?;
        }
        self.emit_to(Some(uid), lumen_types::Event::AiChanged);
        Ok(())
    }

    /// A client for one of `uid`'s providers and a model.
    pub async fn llm(&self, uid: i64, provider_id: i64, model: &str) -> EngineResult<Llm> {
        self.db().owns("ai_providers", provider_id, uid).await?;
        let p = self.db().ai_provider(provider_id).await?;
        let key = self
            .db()
            .ai_provider_key(provider_id)
            .await?
            .and_then(|b| self.unseal(&b));
        if p.kind.needs_key() && key.is_none() {
            return Err(invalid(format!("{} has no API key", p.name)));
        }
        let mut llm = Llm::new(
            p.kind,
            p.name.clone(),
            p.base(),
            key,
            p.headers.clone(),
            model.trim().to_string(),
            http(),
        );
        llm.owner = Some(uid);
        Ok(llm)
    }

    /// The client `uid` configured for a task.
    pub async fn llm_for(&self, uid: i64, task: AiTask) -> EngineResult<Llm> {
        let s = self.ai_settings(uid).await?;
        let m = s.models.for_task(task).ok_or_else(|| {
            invalid(match task {
                AiTask::Embeddings => {
                    "choose an embeddings model in Settings → AI first".to_string()
                }
                AiTask::Transcription => {
                    "choose a transcription model in Settings → AI first".to_string()
                }
                _ => "add an AI provider and choose a model in Settings → AI first".to_string(),
            })
        })?;
        self.llm(uid, m.provider_id.unwrap_or_default(), &m.model)
            .await
    }

    /// Whether `uid` has a model for a task.
    pub async fn ai_ready(&self, uid: i64, task: AiTask) -> bool {
        self.ai_settings(uid)
            .await
            .ok()
            .is_some_and(|s| s.models.for_task(task).is_some())
    }

    /// Log token use for the client's owner.
    pub async fn record_usage(&self, llm: &Llm, task: &str, usage: Usage) {
        if usage == Usage::default() {
            return;
        }
        if let Err(e) = self
            .db()
            .record_ai_usage(
                llm.owner,
                &llm.provider_name,
                &llm.model,
                task,
                usage.input_tokens,
                usage.output_tokens,
            )
            .await
        {
            tracing::warn!(error = %e, "could not record AI usage");
        }
    }

    /// Check one of `uid`'s providers by listing its models.
    pub async fn test_ai_provider(&self, uid: i64, id: i64) -> EngineResult<ProviderTest> {
        self.db().owns("ai_providers", id, uid).await?;
        let llm = self.llm(uid, id, "").await;
        let result = match llm {
            Ok(llm) => llm.list_models().await.map_err(|e| e.to_string()),
            Err(e) => Err(e.to_string()),
        };
        Ok(match result {
            Ok(models) => {
                self.db().record_ai_provider_error(id, None).await?;
                ProviderTest {
                    ok: true,
                    message: format!("Connected; {} models available.", models.len()),
                    models,
                }
            }
            Err(e) => {
                self.db().record_ai_provider_error(id, Some(&e)).await?;
                ProviderTest {
                    ok: false,
                    message: e,
                    models: vec![],
                }
            }
        })
    }

    /// The system prompt every request of `uid` starts with.
    pub async fn base_system_prompt(&self, uid: i64) -> String {
        let s = self.ai_settings(uid).await.unwrap_or_default();
        let mut p = String::from(
            "You are the assistant inside Lumen, a feed reader. You help the user read, \
             understand and organise what they follow. Be accurate and concise; when you \
             mention an entry, link to it.",
        );
        if !s.personal_prompt.trim().is_empty() {
            p.push_str("\n\nAbout the user (their own words):\n");
            p.push_str(s.personal_prompt.trim());
        }
        p
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_is_rendered_and_sanitised() {
        let h = markdown_html("# Hi\n\n**bold** <script>alert(1)</script> [x](https://e.test)");
        assert!(h.contains("<strong>bold</strong>"));
        assert!(!h.contains("<script"));
        assert!(h.contains("href=\"https://e.test\""));
    }

    #[test]
    fn languages() {
        assert_eq!(
            detect_language("The quick brown fox jumps over the lazy dog and keeps running."),
            Some("en")
        );
        assert_eq!(
            detect_language("Der schnelle braune Fuchs springt über den faulen Hund."),
            Some("de")
        );
        assert_eq!(base_language("zh-CN"), "zh");
        assert_eq!(language_name("zh-TW"), "Traditional Chinese");
        assert_eq!(language_name("ja"), "Japanese");
    }
}
