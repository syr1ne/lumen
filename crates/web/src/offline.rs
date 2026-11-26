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
    OWNER.with(|o| o.set(None));
    post("clear-api");
}

// ── Instant first paint (stale-while-revalidate) ────────────────────────────
//
// The page reads the worker's API cache directly to show the last known tree,
// list and article at once; the normal request (network-first in the worker,
// which refreshes the cache) replaces it a moment later. Nothing new is
// stored here: it is the same cache the offline mode uses, with the same
// clearing rules. A marker records whose data it is, so another account's
// answers are never shown.

/// Must match `API` in `sw.js`.
const API_CACHE: &str = "lumen-api-v1";
const OWNER_KEY: &str = "/__lumen/owner";

thread_local! {
    static OWNER: std::cell::Cell<Option<i64>> = const { std::cell::Cell::new(None) };
}

async fn await_promise(p: js_sys::Promise) -> Option<JsValue> {
    wasm_bindgen_futures::JsFuture::from(p).await.ok()
}

async fn api_cache() -> Option<web_sys::Cache> {
    let caches = window().caches().ok()?;
    await_promise(caches.open(API_CACHE)).await?.dyn_into().ok()
}

async fn cached_text(cache: &web_sys::Cache, path: &str) -> Option<String> {
    let opts = web_sys::CacheQueryOptions::new();
    opts.set_ignore_vary(true);
    let hit = await_promise(cache.match_with_str_and_options(path, &opts)).await?;
    let resp: web_sys::Response = hit.dyn_into().ok()?;
    await_promise(resp.text().ok()?).await?.as_string()
}

/// The signed-in account (set before the first read).
pub fn claim_owner(user_id: i64) {
    OWNER.with(|o| o.set(Some(user_id)));
}

/// Record that the cache holds `user_id`'s data; another account's leftovers
/// are dropped first. Reads only accept answers under that marker.
pub async fn claim_cache(user_id: i64) {
    let Some(cache) = api_cache().await else {
        return;
    };
    let owner = cached_text(&cache, OWNER_KEY).await;
    if owner.as_deref() == Some(user_id.to_string().as_str()) {
        return;
    }
    if owner.is_some()
        && let Ok(caches) = window().caches()
    {
        let _ = await_promise(caches.delete(API_CACHE)).await;
    }
    let Some(cache) = api_cache().await else {
        return;
    };
    if let Ok(resp) = web_sys::Response::new_with_opt_str(Some(&user_id.to_string())) {
        let _ = await_promise(cache.put_with_str(OWNER_KEY, &resp)).await;
    }
}

/// The cached answer for `path` (e.g. `/api/tree`), if it belongs to the
/// signed-in user. Never touches the network.
pub async fn cached<T: serde::de::DeserializeOwned>(path: &str) -> Option<T> {
    let me = OWNER.with(|o| o.get())?;
    let cache = api_cache().await?;
    if cached_text(&cache, OWNER_KEY).await? != me.to_string() {
        return None;
    }
    // gloo-net adds a trailing `&` to URLs that already have a query, so the
    // worker stored the request under that spelling.
    let text = match cached_text(&cache, path).await {
        Some(t) => t,
        None if path.contains('?') => cached_text(&cache, &format!("{path}&")).await?,
        None => return None,
    };
    serde_json::from_str(&text).ok()
}
