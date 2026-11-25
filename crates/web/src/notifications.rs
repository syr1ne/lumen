//! Showing notifications from rules: a toast in the app, plus a system
//! notification (Notification API) when the tab is in the background and
//! the browser allowed it.

use leptos::prelude::*;
use wasm_bindgen::{JsCast, prelude::Closure};

use crate::state::App;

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
        Some(id) => app.toast_action(text, "Open", move || {
            app.ensure_cached(id);
            app.activate_entry(id);
        }),
        None => app.toast(text),
    }
}
