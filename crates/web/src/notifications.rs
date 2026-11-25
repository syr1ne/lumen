//! Showing notifications from rules: a toast in the app, plus a system
//! notification (Notification API) when the tab is in the background and
//! the browser allowed it.

use leptos::prelude::*;
use wasm_bindgen::{JsCast, prelude::Closure};

use crate::{i18n::t, state::App};

/// "granted", "denied" or "default" (not asked yet); "unsupported" without the API.
pub fn permission() -> String {
    if js_sys::Reflect::has(&window(), &"Notification".into()).unwrap_or(false) {
        web_sys::Notification::permission().to_string_lossy()
    } else {
        "unsupported".into()
    }
}

trait PermissionStr {
    fn to_string_lossy(&self) -> String;
}

impl PermissionStr for web_sys::NotificationPermission {
    fn to_string_lossy(&self) -> String {
        match self {
            web_sys::NotificationPermission::Granted => "granted",
            web_sys::NotificationPermission::Denied => "denied",
            _ => "default",
        }
        .into()
    }
}

/// Ask the browser for permission; calls `done` with the answer.
pub fn request_permission(done: impl Fn(String) + 'static) {
    if permission() == "unsupported" {
        done("unsupported".into());
        return;
    }
    if let Ok(p) = web_sys::Notification::request_permission() {
        let cb =
            Closure::<dyn FnMut(wasm_bindgen::JsValue)>::new(move |v: wasm_bindgen::JsValue| {
                done(v.as_string().unwrap_or_else(|| "default".into()))
            });
        let _ = p.then(&cb);
        cb.forget();
    }
}

pub fn show(app: App, entry_id: Option<i64>, title: &str, body: Option<&str>) {
    let hidden = document().hidden();
    // The desktop app shows native notifications (web views don't
    // reliably support the Notifications API).
    if hidden && crate::desktop::is_desktop() {
        crate::desktop::fire(
            "notify",
            serde_json::json!({ "title": title, "body": body }),
        );
        return;
    }
    if hidden && permission() == "granted" {
        let opts = web_sys::NotificationOptions::new();
        if let Some(b) = body {
            opts.set_body(b);
        }
        opts.set_tag(&format!("lumen-{}", entry_id.unwrap_or(0)));
        if let Ok(n) = web_sys::Notification::new_with_options(title, &opts) {
            let cb = Closure::<dyn FnMut()>::new(move || {
                let _ = window().focus();
                if let Some(id) = entry_id {
                    app.selected.set(Some(id));
                    app.ensure_cached(id);
                    app.activate_entry(id);
                }
            });
            n.set_onclick(Some(cb.as_ref().unchecked_ref()));
            cb.forget();
        }
        return;
    }
    let text = match body {
        Some(b) => format!("{title} — {b}"),
        None => title.to_string(),
    };
    match entry_id {
        Some(id) => app.toast_action(text, &t("Open"), move || {
            app.ensure_cached(id);
            app.activate_entry(id);
        }),
        None => app.toast(text),
    }
}

// ── Web Push ────────────────────────────────────────────────────────────────

use js_sys::{Function, Object, Promise, Reflect};
use wasm_bindgen::JsValue;
use wasm_bindgen_futures::JsFuture;

fn call(target: &JsValue, method: &str, args: &[JsValue]) -> Result<JsValue, String> {
    let f: Function = Reflect::get(target, &method.into())
        .ok()
        .and_then(|f| f.dyn_into().ok())
        .ok_or_else(|| format!("{method} isn't available"))?;
    let arr = js_sys::Array::new();
    for a in args {
        arr.push(a);
    }
    f.apply(target, &arr).map_err(|e| format!("{e:?}"))
}

async fn wait(p: JsValue) -> Result<JsValue, String> {
    let p: Promise = p.dyn_into().map_err(|_| "not a promise".to_string())?;
    JsFuture::from(p).await.map_err(|e| {
        Reflect::get(&e, &"message".into())
            .ok()
            .and_then(|m| m.as_string())
            .unwrap_or_else(|| format!("{e:?}"))
    })
}

pub fn push_supported() -> bool {
    let nav = window().navigator();
    Reflect::has(&nav, &"serviceWorker".into()).unwrap_or(false)
        && Reflect::has(&window(), &"PushManager".into()).unwrap_or(false)
}

async fn push_manager() -> Result<JsValue, String> {
    let sw = Reflect::get(&window().navigator(), &"serviceWorker".into())
        .map_err(|_| t("no service workers"))?;
    wait(call(&sw, "register", &["/sw.js".into()])?).await?;
    let ready =
        wait(Reflect::get(&sw, &"ready".into()).map_err(|_| t("no service worker"))?).await?;
    Reflect::get(&ready, &"pushManager".into()).map_err(|_| t("push isn't available"))
}

/// Subscribe this browser; returns the subscription JSON for the server.
pub async fn subscribe_push(vapid_b64: &str) -> Result<String, String> {
    use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
    let key = URL_SAFE_NO_PAD
        .decode(vapid_b64)
        .map_err(|e| e.to_string())?;
    let pm = push_manager().await?;
    let opts = Object::new();
    let _ = Reflect::set(&opts, &"userVisibleOnly".into(), &true.into());
    let _ = Reflect::set(
        &opts,
        &"applicationServerKey".into(),
        &js_sys::Uint8Array::from(key.as_slice()),
    );
    let sub = wait(call(&pm, "subscribe", &[opts.into()])?).await?;
    js_sys::JSON::stringify(&sub)
        .map(String::from)
        .map_err(|_| t("couldn't read the subscription"))
}

/// Drop this browser's subscription (best effort).
pub async fn unsubscribe_push() {
    if let Ok(pm) = push_manager().await
        && let Ok(sub) = call(&pm, "getSubscription", &[]).map(wait)
        && let Ok(sub) = sub.await
        && !sub.is_null()
    {
        let _ = call(&sub, "unsubscribe", &[]).map(wait);
    }
}

/// A short name for this device ("Chrome on macOS").
pub fn device_name() -> String {
    let ua = window().navigator().user_agent().unwrap_or_default();
    let browser = if ua.contains("Firefox") {
        "Firefox"
    } else if ua.contains("Edg/") {
        "Edge"
    } else if ua.contains("Chrome") {
        "Chrome"
    } else if ua.contains("Safari") {
        "Safari"
    } else {
        "Browser"
    };
    let os = if ua.contains("Mac OS") {
        if ua.contains("iPhone") || ua.contains("iPad") {
            "iOS"
        } else {
            "macOS"
        }
    } else if ua.contains("Android") {
        "Android"
    } else if ua.contains("Windows") {
        "Windows"
    } else if ua.contains("Linux") {
        "Linux"
    } else {
        "this device"
    };
    format!("{browser} on {os}")
}
