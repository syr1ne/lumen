//! Rebindable shortcuts: per-device overrides of the command registry's
//! default keys, with conflict warnings.

use std::collections::BTreeMap;

use leptos::prelude::*;

use crate::{
    commands::{COMMANDS, Category, Command},
    i18n::t,
    keys::hotkey_matches,
    state::App,
    tf,
    util::{load_pref, save_pref},
};

thread_local! {
    static OVERRIDES: RwSignal<BTreeMap<String, String>> = RwSignal::new(
        load_pref("shortcuts")
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default(),
    );
}

/// Command id → hotkey (e.g. `⌘+Shift+K`), for this device.
pub fn overrides() -> RwSignal<BTreeMap<String, String>> {
    OVERRIDES.with(|o| *o)
}

fn save(map: &BTreeMap<String, String>) {
    save_pref("shortcuts", &serde_json::to_string(map).unwrap_or_default());
}

pub fn set(id: &str, keys: Option<String>) {
    overrides().update(|m| {
        match keys {
            Some(k) => {
                m.insert(id.to_string(), k);
            }
            None => {
                m.remove(id);
            }
        }
        save(m);
    });
}

pub fn reset_all() {
    overrides().update(|m| {
        m.clear();
        save(m);
    });
}

/// The keys shown for a command (its override, else its default).
pub fn keys_for(c: &Command) -> String {
    overrides()
        .with(|m| m.get(c.id).cloned())
        .unwrap_or_else(|| c.keys.to_string())
}

/// The palette's first key for a command, as a `'static` string (overrides
/// are interned once each).
pub fn palette_keys(c: &Command) -> &'static str {
    thread_local! {
        static INTERNED: std::cell::RefCell<std::collections::HashMap<String, &'static str>> = Default::default();
    }
    match overrides().with_untracked(|m| m.get(c.id).cloned()) {
        None => c.keys.split(' ').next().unwrap_or(""),
        Some(k) => INTERNED.with(|i| {
            *i.borrow_mut()
                .entry(k.clone())
                .or_insert_with(|| Box::leak(k.into_boxed_str()))
        }),
    }
}

/// A hotkey spec from a key event (`⌘+Shift+K`, `Alt+ArrowDown`, `G`).
pub fn spec_of(ev: &web_sys::KeyboardEvent) -> Option<String> {
    let key = ev.key();
    if matches!(
        key.as_str(),
        "Shift" | "Control" | "Alt" | "Meta" | "CapsLock" | "Dead" | "Process"
    ) {
        return None;
    }
    // With Alt, macOS changes the character: use the physical key.
    let code = ev.code();
    let base = if let Some(c) = code.strip_prefix("Key") {
        c.to_string()
    } else if let Some(d) = code.strip_prefix("Digit") {
        d.to_string()
    } else if key.chars().count() == 1 {
        key.to_uppercase()
    } else {
        key
    };
    let mut parts = vec![];
    if ev.meta_key() {
        parts.push("⌘".to_string());
    }
    if ev.ctrl_key() {
        parts.push("Ctrl".into());
    }
    if ev.alt_key() {
        parts.push("Alt".into());
    }
    if ev.shift_key() {
        parts.push("Shift".into());
    }
    parts.push(base);
    Some(parts.join("+"))
}

/// Single-key alternatives of a default `keys` string (sequences skipped).
fn defaults(keys: &str) -> impl Iterator<Item = String> + '_ {
    keys.split(' ')
        .filter(|k| !k.is_empty() && !k.contains('·'))
        .map(|k| {
            // "⌘K" / "Alt+⌘S" → "⌘+K" / "Alt+⌘+S" for the matcher.
            let k = k.replace('⌘', "⌘+").replace("++", "+");
            k.trim_end_matches('+').to_string()
        })
}

/// Handle a key press with the overrides. Returns true when it was used
/// (or when it's an overridden command's old key, which now does nothing).
pub fn dispatch(app: App, ev: &web_sys::KeyboardEvent) -> bool {
    let map = overrides().get_untracked();
    if map.is_empty() {
        return false;
    }
    if let Some((id, _)) = map.iter().find(|(_, k)| hotkey_matches(k, ev)) {
        ev.prevent_default();
        crate::commands::run(app, id);
        return true;
    }
    // The old key of a rebound command is free now.
    COMMANDS
        .iter()
        .filter(|c| map.contains_key(c.id))
        .any(|c| defaults(c.keys).any(|d| hotkey_matches(&d, ev)))
}

/// Other commands already using `spec`.
fn conflicts(id: &str, spec: &str) -> Vec<&'static str> {
    let norm = |s: &str| s.to_lowercase().replace(' ', "");
    let target = norm(spec);
    COMMANDS
        .iter()
        .filter(|c| c.id != id)
        .filter(|c| {
            let k = keys_for(c);
            norm(&k) == target || defaults(&k).any(|d| norm(&d) == target)
        })
        .map(|c| c.title)
        .collect()
}

/// Settings › Shortcuts: every command with its keys, rebindable.
#[component]
pub fn ShortcutEditor() -> impl IntoView {
    let app = crate::state::app();
    let recording: RwSignal<Option<&'static str>> = RwSignal::new(None);
    let _ = window_event_listener(leptos::ev::keydown, move |ev| {
        let Some(id) = recording.get_untracked() else {
            return;
        };
        ev.prevent_default();
        ev.stop_immediate_propagation();
        if ev.key() == "Escape" {
            recording.set(None);
            return;
        }
        let Some(spec) = spec_of(&ev) else { return };
        let clash = conflicts(id, &spec);
        if !clash.is_empty() {
            let names: Vec<String> = clash.into_iter().map(t).collect();
            app.toast(tf!(
                "{keys} is also used by “{commands}”",
                keys = spec,
                commands = names.join("”, “")
            ));
        }
        set(id, Some(spec));
        recording.set(None);
    });
    view! {
        <p class="muted small">{t("Click a shortcut to change it, then press the new keys (Esc cancels). Changes are kept on this device.")}</p>
        <div class="row-buttons"><button class="button" on:click=move |_| { reset_all(); app.toast(t("All shortcuts reset")) }>{t("Reset all")}</button></div>
        <div class="shortcuts editable">
            {Category::ALL.into_iter().map(|cat| view! {
                <section>
                    <h3>{t(cat.label())}</h3>
                    <dl>
                        {COMMANDS.iter().filter(|c| c.category == cat && (c.palette || !c.keys.is_empty())).map(|c| {
                            let id = c.id;
                            let custom = move || overrides().with(|m| m.contains_key(id));
                            view! {
                                <div class="shortcut">
                                    <dt>
                                        <button class="keys-btn" class:recording=move || recording.get() == Some(id)
                                            aria-label=tf!("Change the shortcut for {command}", command = t(c.title))
                                            on:click=move |_| recording.set(Some(id))>
                                            {move || if recording.get() == Some(id) {
                                                view! { <span class="muted">{t("Press keys…")}</span> }.into_any()
                                            } else {
                                                let k = keys_for(c);
                                                if k.is_empty() {
                                                    view! { <span class="muted">{t("Add")}</span> }.into_any()
                                                } else {
                                                    view! { <kbd>{k}</kbd> }.into_any()
                                                }
                                            }}
                                        </button>
                                        <Show when=custom>
                                            <span class="pill">{t("Custom")}</span>
                                            <button class="link" on:click=move |_| set(id, None)>{t("Reset")}</button>
                                        </Show>
                                    </dt>
                                    <dd>{t(c.title)}</dd>
                                </div>
                            }
                        }).collect_view()}
                    </dl>
                </section>
            }).collect_view()}
        </div>
    }
}
