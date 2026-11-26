//! Client-side AI state: settings and providers, shared by the settings tab,
//! the reader (summaries, translation) and the chat panel.

use std::collections::{HashMap, HashSet};

use leptos::{prelude::*, task::spawn_local};
use lumen_types::*;

use wasm_bindgen::JsCast;

use crate::{api, i18n::t, state::App, tf};

/// Where the chat is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatView {
    Closed,
    Panel,
    Full,
}

/// A result that may still be on its way.
#[derive(Debug, Clone, PartialEq)]
pub enum Pending<T> {
    Loading,
    Ready(T),
    Failed(String),
}

#[derive(Clone, Copy)]
pub struct AiState {
    pub settings: RwSignal<AiSettings>,
    /// The AI settings have been fetched (or failed to): until then
    /// `ready()` can't tell whether a task is set up.
    pub loaded: RwSignal<bool>,
    pub providers: RwSignal<Vec<AiProvider>>,
    /// Models each provider reported when tested, for the model pickers.
    pub models: RwSignal<HashMap<i64, Vec<String>>>,
    pub summaries: RwSignal<HashMap<i64, Pending<AiSummary>>>,
    /// Full-article translations.
    pub articles: RwSignal<HashMap<i64, Pending<EntryTranslation>>>,
    /// Entries whose translation is shown in the reader.
    pub translated: RwSignal<HashSet<i64>>,
    /// Title / description translations for lists.
    pub list: RwSignal<HashMap<i64, EntryTranslation>>,
    /// The timeline is sorted by AI relevance.
    pub ranking: RwSignal<bool>,
    list_asked: StoredValue<HashSet<i64>>,
    save_queued: StoredValue<bool>,
    // Chat.
    pub chat: RwSignal<ChatView>,
    pub sessions: RwSignal<Vec<ChatSession>>,
    pub session: RwSignal<Option<i64>>,
    pub messages: RwSignal<Vec<ChatMessage>>,
    /// Text to put in the composer (Ask AI, shortcuts).
    pub composer: RwSignal<String>,
    /// Context for the next message instead of the current view's.
    pub forced_context: RwSignal<Option<ChatContext>>,
    /// The user message being edited.
    pub editing: RwSignal<Option<i64>>,
    sessions_queued: StoredValue<bool>,
}

impl Default for AiState {
    fn default() -> Self {
        Self::new()
    }
}

impl AiState {
    pub fn new() -> Self {
        AiState {
            settings: RwSignal::new(AiSettings::default()),
            loaded: RwSignal::new(false),
            providers: RwSignal::new(vec![]),
            models: RwSignal::new(Default::default()),
            summaries: RwSignal::new(Default::default()),
            articles: RwSignal::new(Default::default()),
            translated: RwSignal::new(Default::default()),
            list: RwSignal::new(Default::default()),
            ranking: RwSignal::new(false),
            list_asked: StoredValue::new(Default::default()),
            save_queued: StoredValue::new(false),
            chat: RwSignal::new(ChatView::Closed),
            sessions: RwSignal::new(vec![]),
            session: RwSignal::new(None),
            messages: RwSignal::new(vec![]),
            composer: RwSignal::new(String::new()),
            forced_context: RwSignal::new(None),
            editing: RwSignal::new(None),
            sessions_queued: StoredValue::new(false),
        }
    }

    pub fn load(&self) {
        let this = *self;
        spawn_local(async move {
            if let Ok(s) = api::ai_settings().await {
                if s.output_language != this.settings.with_untracked(|x| x.output_language.clone())
                {
                    this.clear_translations();
                }
                this.settings.set(s);
            }
            this.loaded.set(true);
            if let Ok(p) = api::ai_providers().await {
                this.providers.set(p);
            }
        });
    }

    /// Change a setting and save it (debounced).
    pub fn update(&self, app: App, f: impl FnOnce(&mut AiSettings)) {
        let lang = self.settings.with_untracked(|s| s.output_language.clone());
        self.settings.update(f);
        if self.settings.with_untracked(|s| s.output_language != lang) {
            self.clear_translations();
        }
        if self.save_queued.get_value() {
            return;
        }
        self.save_queued.set_value(true);
        let this = *self;
        set_timeout(
            move || {
                this.save_queued.set_value(false);
                let s = this.settings.get_untracked();
                spawn_local(async move {
                    match api::save_ai_settings(&s).await {
                        Ok(saved) => this.settings.set(saved),
                        Err(e) => app.error(tf!("Couldn't save AI settings: {e}", e = e)),
                    }
                });
            },
            std::time::Duration::from_millis(400),
        );
    }

    /// Whether a task has a model configured.
    pub fn ready(&self, task: AiTask) -> bool {
        self.settings.with(|s| s.models.for_task(task).is_some())
    }

    /// The language AI output should be written in.
    pub fn output_language(&self) -> String {
        let l = self.settings.with_untracked(|s| s.output_language.clone());
        if !l.trim().is_empty() {
            return l;
        }
        browser_language()
    }

    /// Summarise an entry. `auto`: the entry was just opened, so only show a
    /// cached summary or one auto-summary asks for.
    pub fn summarize(&self, app: App, id: i64, refresh: bool, auto: bool) {
        if !self.ready(AiTask::Summary) {
            if !auto {
                app.error(t("Add an AI provider in Settings → AI first"));
            }
            return;
        }
        if auto && self.summaries.with_untracked(|s| s.contains_key(&id)) {
            return;
        }
        let show_loading = !auto || self.settings.with_untracked(|s| s.auto_summary);
        if show_loading {
            self.summaries.update(|s| {
                s.insert(id, Pending::Loading);
            });
        }
        let this = *self;
        let language = self.output_language();
        spawn_local(async move {
            let req = SummaryRequest {
                language,
                refresh,
                auto,
            };
            let r = api::summarize(id, &req).await;
            this.summaries.update(|s| match r {
                Ok(Some(sum)) => {
                    s.insert(id, Pending::Ready(sum));
                }
                Ok(None) => {
                    s.remove(&id);
                }
                Err(e) if auto => {
                    s.remove(&id);
                    leptos::logging::warn!("summary: {e}");
                }
                Err(e) => {
                    s.insert(id, Pending::Failed(e.message));
                }
            });
        });
    }

    /// Show or hide the reader translation of an entry.
    pub fn toggle_translation(&self, app: App, id: i64) {
        if self.translated.with_untracked(|t| t.contains(&id)) {
            self.translated.update(|t| {
                t.remove(&id);
            });
            return;
        }
        if !self.ready(AiTask::Translation) {
            app.error(t("Add an AI provider in Settings → AI first"));
            return;
        }
        self.translated.update(|t| {
            t.insert(id);
        });
        let lang = self.output_language();
        let have = match self.articles.with_untracked(|a| a.get(&id).cloned()) {
            Some(Pending::Loading) => true,
            Some(Pending::Ready(t)) => t.language == lang && !t.same_language,
            _ => false,
        };
        if !have {
            self.translate_article(app, id, false);
        }
    }

    fn translate_article(&self, app: App, id: i64, auto: bool) {
        if !auto {
            self.articles.update(|a| {
                a.insert(id, Pending::Loading);
            });
        }
        let this = *self;
        let language = self.output_language();
        spawn_local(async move {
            let req = TranslateRequest {
                entry_ids: vec![id],
                fields: TranslateFields::Content,
                language,
                auto,
            };
            match api::translate(&req).await {
                Ok(mut v) if !v.is_empty() => {
                    let tr = v.remove(0);
                    if tr.same_language && !auto {
                        app.toast(t("This entry is already in your language"));
                        this.translated.update(|s| {
                            s.remove(&id);
                        });
                    }
                    if auto && !tr.same_language {
                        this.translated.update(|s| {
                            s.insert(id);
                        });
                    }
                    this.articles.update(|a| {
                        a.insert(id, Pending::Ready(tr));
                    });
                }
                Ok(_) => {
                    this.articles.update(|a| {
                        a.remove(&id);
                    });
                }
                Err(e) => {
                    if auto {
                        this.articles.update(|a| {
                            a.remove(&id);
                        });
                    } else {
                        this.articles.update(|a| {
                            a.insert(id, Pending::Failed(e.message));
                        });
                    }
                }
            }
        });
    }

    /// An entry was opened in the reader.
    pub fn on_open(&self, app: App, id: i64) {
        if self.ready(AiTask::Summary) {
            self.summarize(app, id, false, true);
        }
        if self.ready(AiTask::Translation) && !self.articles.with_untracked(|a| a.contains_key(&id))
        {
            self.translate_article(app, id, true);
        }
    }

    /// Translate titles and descriptions of listed entries (cached ones and
    /// those in feeds with auto-translate on).
    pub fn translate_list(&self, ids: Vec<i64>) {
        if !self.ready(AiTask::Translation) {
            return;
        }
        let todo: Vec<i64> = self.list_asked.with_value(|asked| {
            ids.into_iter()
                .filter(|id| !asked.contains(id))
                .take(40)
                .collect()
        });
        if todo.is_empty() {
            return;
        }
        self.list_asked
            .update_value(|a| a.extend(todo.iter().copied()));
        let this = *self;
        let language = self.output_language();
        spawn_local(async move {
            let req = TranslateRequest {
                entry_ids: todo,
                fields: TranslateFields::Summary,
                language,
                auto: true,
            };
            if let Ok(v) = api::translate(&req).await {
                this.list.update(|m| {
                    for t in v.into_iter().filter(|t| !t.same_language) {
                        m.insert(t.entry_id, t);
                    }
                });
            }
        });
    }

    /// Forget translations (the output language changed).
    pub fn clear_translations(&self) {
        self.list.update(|m| m.clear());
        self.articles.update(|m| m.clear());
        self.list_asked.update_value(|a| a.clear());
    }

    // ── Chat ────────────────────────────────────────────────────────────

    pub fn reload_sessions(&self) {
        if self.sessions_queued.get_value() {
            return;
        }
        self.sessions_queued.set_value(true);
        let this = *self;
        set_timeout(
            move || {
                this.sessions_queued.set_value(false);
                spawn_local(async move {
                    if let Ok(s) = api::chats().await {
                        this.sessions.set(s);
                    }
                });
            },
            std::time::Duration::from_millis(150),
        );
    }

    /// Show a session's messages.
    pub fn open_session(&self, id: i64) {
        self.session.set(Some(id));
        let this = *self;
        spawn_local(async move {
            if let Ok(t) = api::chat(id).await
                && this.session.get_untracked() == Some(id)
            {
                this.messages.set(t.messages);
            }
            this.reload_sessions();
        });
    }

    pub fn new_session(&self) {
        self.session.set(None);
        self.messages.set(vec![]);
        self.editing.set(None);
    }

    /// A message arrived over the event stream.
    pub fn on_message(&self, m: ChatMessage) {
        if self.session.get_untracked() != Some(m.session_id) {
            self.reload_sessions();
            return;
        }
        self.messages
            .update(|list| match list.iter_mut().find(|x| x.id == m.id) {
                Some(x) => *x = m,
                None => {
                    list.push(m);
                    list.sort_by_key(|x| x.id);
                }
            });
    }

    /// Show a thread returned by the server without losing newer updates
    /// that already arrived as events (a fast answer can finish before the
    /// request that started it returns).
    pub fn set_thread(&self, t: ChatThread) {
        if self.session.get_untracked() != Some(t.session.id) {
            return;
        }
        self.messages.update(|local| {
            let merged: Vec<ChatMessage> = t
                .messages
                .into_iter()
                .map(|m| match local.iter().find(|x| x.id == m.id) {
                    Some(l)
                        if m.status == MessageStatus::Streaming
                            && (l.status != MessageStatus::Streaming
                                || l.parts.len() > m.parts.len()) =>
                    {
                        l.clone()
                    }
                    _ => m,
                })
                .collect();
            *local = merged;
        });
    }

    pub fn streaming(&self) -> bool {
        self.messages.with(|m| {
            m.last()
                .is_some_and(|x| x.status == MessageStatus::Streaming)
        })
    }

    pub fn has_unread(&self) -> bool {
        self.sessions.with(|s| s.iter().any(|x| x.unread))
    }

    /// Searches use embeddings.
    pub fn semantic_ready(&self) -> bool {
        self.settings
            .with_untracked(|s| s.semantic_index && s.models.for_task(AiTask::Embeddings).is_some())
    }

    /// Read an entry aloud (again: stop).
    pub fn read_aloud(&self, app: App, id: i64) {
        let tts = self.settings.with_untracked(|s| s.tts.clone());
        let Some(e) = app.cache.with_untracked(|c| c.get(&id).cloned()) else {
            app.ensure_cached(id);
            app.toast(t("Loading the entry…"));
            return;
        };
        if tts.engine != TtsEngine::Browser {
            let feed = e
                .feed_id
                .and_then(|f| app.feed(f))
                .map(|f| f.display_title().to_string());
            app.player.play_url(
                app,
                crate::player::Track {
                    entry_id: id,
                    url: format!("/api/entries/{id}/speech"),
                    title: e.title.clone().unwrap_or_else(|| t("Untitled")),
                    feed,
                    image: None,
                },
            );
            app.toast(t("Preparing audio…"));
            return;
        }
        let Some(synth) = web_sys::window().and_then(|w| w.speech_synthesis().ok()) else {
            app.error(t("This browser can't read text aloud"));
            return;
        };
        if synth.speaking() {
            synth.cancel();
            return;
        }
        let html = e
            .content_readable
            .clone()
            .or(e.content_html.clone())
            .or(e.description.clone())
            .unwrap_or_default();
        let text = format!(
            "{}. {}",
            e.title.clone().unwrap_or_default(),
            crate::util::html_text(&html)
        );
        let Ok(u) = web_sys::SpeechSynthesisUtterance::new_with_text(&text) else {
            return;
        };
        if !tts.voice.is_empty()
            && let Some(v) = synth
                .get_voices()
                .iter()
                .filter_map(|v| v.dyn_into::<web_sys::SpeechSynthesisVoice>().ok())
                .find(|v| v.name() == tts.voice)
        {
            u.set_voice(Some(&v));
        }
        if let Some(lang) = e.language.as_deref() {
            u.set_lang(lang);
        }
        let rate = app.ui.with_untracked(|u| u.player_rate);
        u.set_rate(if rate > 0.0 { rate as f32 } else { 1.0 });
        synth.speak(&u);
    }

    pub fn bilingual(&self) -> bool {
        self.settings
            .with(|s| s.translation_mode == TranslationMode::Bilingual)
    }
}

pub fn browser_language() -> String {
    web_sys::window()
        .and_then(|w| w.navigator().language())
        .unwrap_or_else(|| "en".into())
}

/// Output languages offered in the picker (tag, name).
pub const LANGUAGES: &[(&str, &str)] = &[
    ("", "Same as the browser"),
    ("en", "English"),
    ("zh-CN", "简体中文"),
    ("zh-TW", "繁體中文"),
    ("ja", "日本語"),
    ("ko", "한국어"),
    ("es", "Español"),
    ("fr", "Français"),
    ("de", "Deutsch"),
    ("it", "Italiano"),
    ("pt", "Português"),
    ("ru", "Русский"),
    ("nl", "Nederlands"),
    ("pl", "Polski"),
    ("tr", "Türkçe"),
    ("uk", "Українська"),
    ("ar", "العربية"),
    ("hi", "हिन्दी"),
    ("vi", "Tiếng Việt"),
    ("id", "Bahasa Indonesia"),
];
