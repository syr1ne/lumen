//! The bridge to the desktop app (ADR 0010). In the Tauri window the page
//! can call a few shell commands (badge, notifications, links, settings,
//! updates) and receives menu commands and deep links as DOM events. In a
//! browser none of this exists and every function here does nothing.

use leptos::{prelude::*, task::spawn_local};
use serde::{Deserialize, de::DeserializeOwned};
use wasm_bindgen::{JsCast, JsValue};

use crate::{commands, i18n::t, state::App, tf};

fn internals() -> Option<JsValue> {
    js_sys::Reflect::get(&window(), &JsValue::from_str("__TAURI_INTERNALS__"))
        .ok()
        .filter(|v| v.is_object())
}

/// Running inside the desktop app.
pub fn is_desktop() -> bool {
    internals().is_some()
}

/// Call a shell command.
pub async fn invoke<T: DeserializeOwned>(cmd: &str, args: serde_json::Value) -> Result<T, String> {
    let i = internals().ok_or("not the desktop app")?;
    let f: js_sys::Function = js_sys::Reflect::get(&i, &JsValue::from_str("invoke"))
        .map_err(|_| "no invoke")?
        .dyn_into()
        .map_err(|_| "no invoke")?;
    let args = js_sys::JSON::parse(&args.to_string()).map_err(|_| "bad arguments")?;
    let promise: js_sys::Promise = f
        .call2(&i, &JsValue::from_str(cmd), &args)
        .map_err(|e| e.as_string().unwrap_or_else(|| "failed".into()))?
        .dyn_into()
        .map_err(|_| "no promise")?;
    let v = wasm_bindgen_futures::JsFuture::from(promise)
        .await
        .map_err(|e| e.as_string().unwrap_or_else(|| format!("{e:?}")))?;
    let json = if v.is_undefined() {
        "null".to_string()
    } else {
        js_sys::JSON::stringify(&v)
            .ok()
            .and_then(|s| s.as_string())
            .unwrap_or_else(|| "null".into())
    };
    serde_json::from_str(&json).map_err(|e| e.to_string())
}

/// The address of a clicked link to another site (web links only), if the
/// click wasn't already handled by the page.
fn external_link(ev: &web_sys::Event) -> Option<String> {
    if ev.default_prevented() {
        return None;
    }
    let anchor = ev
        .target()?
        .dyn_into::<web_sys::Element>()
        .ok()?
        .closest("a[href]")
        .ok()??
        .dyn_into::<web_sys::HtmlAnchorElement>()
        .ok()?;
    if anchor.has_attribute("download") {
        return None;
    }
    let href = anchor.href();
    let here = window().location().origin().ok()?;
    let u = web_sys::Url::new(&href).ok()?;
    (matches!(u.protocol().as_str(), "http:" | "https:") && u.origin() != here).then_some(href)
}

/// Call a shell command and ignore the answer.
pub fn fire(cmd: &'static str, args: serde_json::Value) {
    if !is_desktop() {
        return;
    }
    spawn_local(async move {
        let _ = invoke::<serde_json::Value>(cmd, args).await;
    });
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DeepLink {
    Subscribe { url: String },
    Entry { id: i64 },
}

#[derive(Debug, Clone, Deserialize)]
pub struct DesktopInfo {
    pub version: String,
    /// `desktop`, `ios` or `android` (older desktop builds don't send it).
    #[serde(default = "desktop_platform")]
    pub platform: String,
    pub mode: Option<String>,
    pub server_url: Option<String>,
    pub close_to_tray: bool,
    pub launch_at_login: bool,
    pub updater: bool,
    pub pending_link: Option<DeepLink>,
}

fn desktop_platform() -> String {
    "desktop".into()
}

impl DesktopInfo {
    /// The iPhone (or another phone) app: no tray, login item or updater.
    pub fn is_phone(&self) -> bool {
        self.platform != "desktop"
    }
}

#[derive(Debug, Clone, Deserialize)]
struct UpdateInfo {
    version: String,
}

fn open_link(app: App, link: DeepLink) {
    match link {
        DeepLink::Subscribe { url } => {
            app.add_feed_prefill.set(Some(url));
            app.modal.set(crate::state::Modal::AddFeed);
        }
        DeepLink::Entry { id } => {
            app.ensure_cached(id);
            app.activate_entry(id);
        }
    }
}

/// Look for an update; `manual` also reports "up to date" and errors.
pub fn check_updates(app: App, manual: bool) {
    spawn_local(async move {
        match invoke::<Option<UpdateInfo>>("check_update", serde_json::json!({})).await {
            Ok(Some(u)) => app.toast_action(
                tf!("Lumen {version} is available", version = u.version),
                &t("Restart to update"),
                move || {
                    spawn_local(async move {
                        app.toast(t("Downloading the update…"));
                        if let Err(e) = invoke::<()>("install_update", serde_json::json!({})).await
                        {
                            app.error(e);
                        }
                    })
                },
            ),
            Ok(None) if manual => app.toast(t("Lumen is up to date")),
            Err(e) if manual => app.error(e),
            _ => {}
        }
    });
}

fn detail(ev: &web_sys::Event) -> Option<JsValue> {
    ev.dyn_ref::<web_sys::CustomEvent>().map(|e| e.detail())
}

/// Hook the page up to the shell (no-op in a browser).
pub fn install(app: App) {
    if !is_desktop() {
        return;
    }
    let _ = window_event_listener_untyped("lumen-command", move |ev| {
        let Some(id) = detail(&ev).and_then(|d| d.as_string()) else {
            return;
        };
        match id.as_str() {
            "desktop.check_updates" => check_updates(app, true),
            "desktop.update_ready" => check_updates(app, false),
            other => commands::run(app, other),
        }
    });
    let _ = window_event_listener_untyped("lumen-deeplink", move |ev| {
        let link = detail(&ev)
            .and_then(|d| js_sys::JSON::stringify(&d).ok())
            .and_then(|s| s.as_string())
            .and_then(|s| serde_json::from_str::<DeepLink>(&s).ok());
        if let Some(l) = link {
            open_link(app, l);
        }
    });
    spawn_local(async move {
        if let Ok(info) = invoke::<DesktopInfo>("desktop_info", serde_json::json!({})).await
            && let Some(l) = info.pending_link
        {
            open_link(app, l);
        }
    });
    // Links to other sites open in the system browser. iOS has no second
    // window for `target=_blank`, so catch those clicks here instead of
    // relying on the shell's new-window handler.
    let _ = window_event_listener_untyped("click", move |ev| {
        let Some(href) = external_link(&ev) else {
            return;
        };
        ev.prevent_default();
        fire("open_external", serde_json::json!({ "url": href }));
    });
    // Unread count on the dock badge and in the tray.
    Effect::new(move |_| {
        let show = app.ui.with(|u| u.dock_badge);
        let n = if show {
            app.tree.with(|t| t.total_unread).max(0)
        } else {
            0
        };
        fire("set_unread", serde_json::json!({ "count": n }));
    });
}

/// Settings › General › Desktop.
#[component]
pub fn DesktopSection() -> impl IntoView {
    let app = crate::state::app();
    let info: RwSignal<Option<DesktopInfo>> = RwSignal::new(None);
    spawn_local(async move {
        if let Ok(i) = invoke::<DesktopInfo>("desktop_info", serde_json::json!({})).await {
            info.set(Some(i));
        }
    });
    let set = move |key: &'static str, value: bool| {
        spawn_local(async move {
            match invoke::<()>(
                "set_desktop_pref",
                serde_json::json!({ "key": key, "value": value }),
            )
            .await
            {
                Ok(()) => info.update(|i| {
                    if let Some(i) = i {
                        match key {
                            "close_to_tray" => i.close_to_tray = value,
                            _ => i.launch_at_login = value,
                        }
                    }
                }),
                Err(e) => app.error(e),
            }
        });
    };
    view! {
        {move || info.get().map(|i| {
            let server = match (i.mode.as_deref(), i.server_url.as_deref()) {
                (Some("remote"), Some(u)) => tf!("Connected to {url}", url = u),
                _ => t("Lumen runs on this computer"),
            };
            let phone = i.is_phone();
            view! {
                <section class="settings-section">
                    <h3>{if phone { t("iPhone app") } else { t("Desktop app") }}</h3>
                    {(!phone).then(|| view! {
                    <label class="setting">
                        <span class="setting-text"><span>{t("Open at login")}</span><small>{t("Starts in the tray, ready with new entries.")}</small></span>
                        <input type="checkbox" class="switch" role="switch" prop:checked=i.launch_at_login
                            on:change=move |ev| set("launch_at_login", event_target_checked(&ev)) />
                    </label>
                    <label class="setting">
                        <span class="setting-text"><span>{t("Keep running in the tray when the window is closed")}</span></span>
                        <input type="checkbox" class="switch" role="switch" prop:checked=i.close_to_tray
                            on:change=move |ev| set("close_to_tray", event_target_checked(&ev)) />
                    </label>
                    })}
                    <label class="setting">
                        <span class="setting-text"><span>{t("Unread count on the app icon")}</span></span>
                        <input type="checkbox" class="switch" role="switch" prop:checked=move || app.ui.with(|u| u.dock_badge)
                            on:change=move |ev| { let v = event_target_checked(&ev); app.update_ui(move |u| u.dock_badge = v) } />
                    </label>
                    <div class="setting">
                        <span class="setting-text"><span>{t("Server")}</span><small>{server}</small></span>
                        <button class="button" on:click=move |_| fire("switch_server", serde_json::json!({}))>{t("Switch…")}</button>
                    </div>
                    <div class="setting">
                        <span class="setting-text"><span>{format!("Lumen {}", i.version)}</span>
                            <small>{if phone { t("Updates come through the App Store or TestFlight.") } else if i.updater { t("Updates come from GitHub Releases.") } else { t("This build doesn't update itself.") }}</small></span>
                        {i.updater.then(|| view! {
                            <button class="button" on:click=move |_| check_updates(app, true)>{t("Check for updates")}</button>
                        })}
                    </div>
                </section>
            }
        })}
    }
}
