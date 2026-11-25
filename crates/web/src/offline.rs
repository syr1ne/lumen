//! The offline cache's page side (the work is in `sw.js`): register the
//! service worker, replay queued changes when back online, and clear cached
//! account data on sign-in and sign-out.

use leptos::prelude::*;
use wasm_bindgen::{JsCast, JsValue};

fn service_worker() -> Option<JsValue> {
    let sw =
        js_sys::Reflect::get(&window().navigator(), &JsValue::from_str("serviceWorker")).ok()?;
    (!sw.is_undefined()).then_some(sw)
}

fn post(message: &str) {
    let Some(sw) = service_worker() else { return };
    let Ok(controller) = js_sys::Reflect::get(&sw, &JsValue::from_str("controller")) else {
        return;
    };
    if controller.is_null() || controller.is_undefined() {
        return;
    }
    if let Ok(f) = js_sys::Reflect::get(&controller, &JsValue::from_str("postMessage"))
        .and_then(|f| f.dyn_into::<js_sys::Function>())
    {
        let _ = f.call1(&controller, &JsValue::from_str(message));
    }
}

/// Register the worker and replay queued changes whenever the browser
/// comes back online.
pub fn install() {
    let Some(sw) = service_worker() else { return };
    if let Ok(f) = js_sys::Reflect::get(&sw, &JsValue::from_str("register"))
        .and_then(|f| f.dyn_into::<js_sys::Function>())
    {
        let _ = f.call1(&sw, &JsValue::from_str("/sw.js"));
    }
    post("replay");
    let _ = window_event_listener_untyped("online", |_| post("replay"));
}

/// Forget cached account data (sign-in, sign-out).
pub fn clear_account_data() {
    post("clear-api");
}
