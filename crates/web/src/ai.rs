//! Client-side AI state: settings and providers, shared by the settings tab,
//! the reader (summaries, translation) and the chat panel.

use std::collections::{HashMap, HashSet};

use leptos::{prelude::*, task::spawn_local};
use lumen_types::*;

use crate::{api, state::App};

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
            providers: RwSignal::new(vec![]),
            models: RwSignal::new(Default::default()),
            summaries: RwSignal::new(Default::default()),
            articles: RwSignal::new(Default::default()),
            translated: RwSignal::new(Default::default()),
            list: RwSignal::new(Default::default()),
            ranking: RwSignal::new(false),
            list_asked: StoredValue::new(Default::default()),
            save_queued: StoredValue::new(false),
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
                        Err(e) => app.error(format!("Couldn't save AI settings: {e}")),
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
                app.error("Add an AI provider in Settings → AI first");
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
            app.error("Add an AI provider in Settings → AI first");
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
                    let t = v.remove(0);
                    if t.same_language && !auto {
                        app.toast("This entry is already in your language");
                        this.translated.update(|s| {
                            s.remove(&id);
                        });
                    }
                    if auto && !t.same_language {
                        this.translated.update(|s| {
                            s.insert(id);
                        });
                    }
                    this.articles.update(|a| {
                        a.insert(id, Pending::Ready(t));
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
