//! Client-side AI state: settings and providers, shared by the settings tab,
//! the reader (summaries, translation) and the chat panel.

use leptos::{prelude::*, task::spawn_local};
use lumen_types::*;

use crate::{api, state::App};

#[derive(Clone, Copy)]
pub struct AiState {
    pub settings: RwSignal<AiSettings>,
    pub providers: RwSignal<Vec<AiProvider>>,
    /// Models each provider reported when tested, for the model pickers.
    pub models: RwSignal<std::collections::HashMap<i64, Vec<String>>>,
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
            save_queued: StoredValue::new(false),
        }
    }

    pub fn load(&self) {
        let this = *self;
        spawn_local(async move {
            if let Ok(s) = api::ai_settings().await {
                this.settings.set(s);
            }
            if let Ok(p) = api::ai_providers().await {
                this.providers.set(p);
            }
        });
    }

    /// Change a setting and save it (debounced).
    pub fn update(&self, app: App, f: impl FnOnce(&mut AiSettings)) {
        self.settings.update(f);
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
        let l = self.settings.with(|s| s.output_language.clone());
        if !l.trim().is_empty() {
            return l;
        }
        browser_language()
    }

    pub fn provider_name(&self, id: Option<i64>) -> Option<String> {
        let id = id?;
        self.providers
            .with(|p| p.iter().find(|x| x.id == id).map(|x| x.name.clone()))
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
