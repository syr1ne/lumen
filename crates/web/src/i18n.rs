//! UI languages: English (built in), Simplified Chinese and Japanese.
//!
//! English text is the key: `t("Settings")` returns the translation for the
//! active language, or the English text when there is none, so a missing
//! translation never breaks the UI. Catalogs are `locales/<lang>.json`
//! (flat `{"English": "翻译"}` maps), fetched once at start-up so they don't
//! add to the app bundle. Changing the language reloads the page.

use std::{cell::RefCell, collections::HashMap};

/// Supported languages: (code, name in that language).
pub const LANGUAGES: [(&str, &str); 3] =
    [("en", "English"), ("zh-CN", "简体中文"), ("ja", "日本語")];

thread_local! {
    static CATALOG: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
    static LANG: RefCell<String> = RefCell::new("en".into());
}

/// The active language code.
pub fn lang() -> String {
    LANG.with(|l| l.borrow().clone())
}

/// Translate `text` (English) into the active language.
pub fn t(text: &str) -> String {
    CATALOG
        .with(|c| c.borrow().get(text).cloned())
        .unwrap_or_else(|| text.to_string())
}

/// Translate `template` and fill `{name}` placeholders.
pub fn tf(template: &str, args: &[(&str, &dyn std::fmt::Display)]) -> String {
    let mut out = t(template);
    for (k, v) in args {
        out = out.replace(&format!("{{{k}}}"), &v.to_string());
    }
    out
}

/// `tf!("{n} unread", n = count)`.
#[macro_export]
macro_rules! tf {
    ($tmpl:expr $(, $k:ident = $v:expr)* $(,)?) => {
        $crate::i18n::tf($tmpl, &[$((stringify!($k), &$v as &dyn std::fmt::Display)),*])
    };
}

/// The language to use: the saved choice, else the browser's.
fn pick(saved: Option<String>) -> String {
    let wanted = saved.filter(|s| !s.is_empty()).unwrap_or_else(|| {
        leptos::prelude::window()
            .navigator()
            .language()
            .unwrap_or_default()
    });
    let w = wanted.to_lowercase();
    if w.starts_with("zh") {
        "zh-CN".into()
    } else if w.starts_with("ja") {
        "ja".into()
    } else {
        "en".into()
    }
}

/// Load the catalog for the saved (or browser) language before the UI
/// mounts. English needs nothing.
pub async fn load(saved: Option<String>) {
    let code = pick(saved);
    if code != "en"
        && let Ok(resp) = gloo_net::http::Request::get(&format!("/locales/{code}.json"))
            .send()
            .await
        && resp.ok()
        && let Ok(map) = resp.json::<HashMap<String, String>>().await
    {
        CATALOG
            .with(|c| *c.borrow_mut() = map.into_iter().filter(|(_, v)| !v.is_empty()).collect());
    }
    if let Some(root) = leptos::prelude::document().document_element() {
        let _ = root.set_attribute("lang", &code);
    }
    LANG.with(|l| *l.borrow_mut() = code);
}

/// The language saved on this device (so the sign-in screen is translated
/// too); the account setting wins once signed in.
pub fn device_language() -> Option<String> {
    crate::util::load_pref("language")
}

/// Switch language and reload.
pub fn switch(code: &str) {
    crate::util::save_pref("language", code);
    let _ = leptos::prelude::window().location().reload();
}
