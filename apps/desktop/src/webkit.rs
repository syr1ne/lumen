//! macOS: lets a click in the app count for the videos it then opens.
//!
//! In Low Power Mode, WebKit refuses `play()` on every `<video>` that isn't
//! started by a user gesture *in its own document* ("Video low power mode
//! restriction"), whatever `mediaTypesRequiringUserActionForPlayback`
//! says. The click that opens a video happens in the app's page, while
//! YouTube's player starts the video a second later in its own frame (two
//! frames down: the page frames the server's `/embed/youtube/<id>`, which
//! frames the player), so videos never started by themselves there; Chrome
//! has no such rule, which is why the web app played them at once.
//!
//! WebKit's `MediaUserGestureInheritsFromDocument` preference makes a
//! frame's `play()` count as user-initiated once the person has interacted
//! with the top document, the way Chrome's sticky user activation does.
//! Nothing plays before the first click or key press in the window. It is
//! an internal WebKit feature, so it is looked up by name and skipped (with
//! a log line) if a WebKit doesn't have it.

#![allow(unsafe_code)]

use std::ffi::c_void;

use objc2::{
    msg_send,
    rc::Retained,
    runtime::{AnyClass, AnyObject},
    sel,
};
use objc2_foundation::{NSArray, NSString};

const FEATURE: &str = "MediaUserGestureInheritsFromDocument";

/// Turns the preference on for the web view behind `webview` (a `WKWebView`
/// pointer from `with_webview`). Call it on the main thread.
pub fn inherit_media_gestures(webview: *mut c_void) {
    match enable(webview.cast()) {
        Ok(()) => tracing::debug!("media playback follows the window's user gestures"),
        Err(why) => tracing::info!(why, "videos may need a click to start in Low Power Mode"),
    }
}

fn enable(webview: *mut AnyObject) -> Result<(), &'static str> {
    if webview.is_null() {
        return Err("no web view");
    }
    let class = AnyClass::get(c"WKPreferences").ok_or("no WKPreferences")?;
    if !class.metaclass().responds_to(sel!(_features))
        || !class.responds_to(sel!(_setEnabled:forFeature:))
    {
        return Err("this WebKit has no feature switches");
    }
    // SAFETY: `webview` is the live WKWebView Tauri hands to `with_webview`
    // (on the main thread). `configuration` returns a copy that shares the
    // web view's WKPreferences object, so the change reaches the page. Every
    // private selector is checked with `responds_to` before it is sent.
    unsafe {
        let webview = &*webview;
        let config: Option<Retained<AnyObject>> = msg_send![webview, configuration];
        let config = config.ok_or("no configuration")?;
        let mtypes: usize = msg_send![&*config, mediaTypesRequiringUserActionForPlayback];
        tracing::debug!(
            media_types_requiring_user_action = mtypes,
            "web view autoplay setting"
        );
        let prefs: Option<Retained<AnyObject>> = msg_send![&*config, preferences];
        let prefs = prefs.ok_or("no preferences")?;
        let features: Option<Retained<NSArray<AnyObject>>> = msg_send![class, _features];
        let features = features.ok_or("no feature list")?;
        let want = NSString::from_str(FEATURE);
        for feature in features.iter() {
            if !feature.class().responds_to(sel!(key)) {
                continue;
            }
            let key: Option<Retained<NSString>> = msg_send![&*feature, key];
            if key.is_some_and(|k| *k == *want) {
                let () = msg_send![&*prefs, _setEnabled: true, forFeature: &*feature];
                return Ok(());
            }
        }
    }
    Err("this WebKit doesn't have the preference")
}
