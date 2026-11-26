//! Lumen web UI: Leptos (client-side rendered) compiled to WASM.

mod about;
mod ai;
mod api;
mod appearance;
mod auth;
mod commands;
mod components;
mod desktop;
mod highlights;
pub mod i18n;
mod icons;
mod keys;
mod media;
mod notifications;
mod offline;
mod player;
mod reader_extras;
mod router;
mod shortcuts;
mod spotlight;
mod sse;
mod state;
mod util;

use leptos::{prelude::*, task::spawn_local};

use crate::{
    components::{
        add_feed::AddFeed,
        dialogs::{EditFeed, EditFolder, MoveTo},
        media::{CornerPlayer, ExpandedPlayer, Lightbox},
        overlays::{ContextMenu, DataDialog, EntryMenu, HelpDialog, Toasts},
        palette::Palette,
        reader::Reader,
        settings::SettingsDialog,
        sidebar::Sidebar,
        timeline::Timeline,
    },
    i18n::t,
    state::{App, Modal, Pane, SettingsTab},
    util::{load_pref, save_pref},
};

fn main() {
    about::install_panic_screen();
    offline::install();
    leptos::mount::mount_to_body(Root);
}

/// Sign-in gate: the app appears once someone is signed in.
#[component]
fn Root() -> impl IntoView {
    let status = RwSignal::new(None::<Result<lumen_types::AuthStatus, String>>);
    spawn_local(async move {
        i18n::load(i18n::device_language()).await;
        status.set(Some(api::auth_status().await.map_err(|e| e.message)));
    });
    let signed_in = Callback::new(move |user: lumen_types::User| {
        offline::clear_account_data();
        status.update(|s| {
            if let Some(Ok(s)) = s {
                s.setup_needed = false;
                s.user = Some(user);
            }
        })
    });
    move || {
        match status.get() {
        None => view! { <div class="auth-loading" aria-busy="true"></div> }.into_any(),
        Some(Err(e)) => view! {
            <main class="auth"><div class="auth-card">
                <h1>{t("Can't reach Lumen")}</h1>
                <p class="muted">{e}</p>
                <button class="button primary" on:click=move |_| { let _ = window().location().reload(); }>{t("Try again")}</button>
            </div></main>
        }.into_any(),
        Some(Ok(s)) => match s.user.clone() {
            Some(user) => {
                provide_context(auth::Session { user: RwSignal::new(user) });
                view! { <MainApp /> }.into_any()
            }
            None => view! { <auth::AuthScreen status=s on_signed_in=signed_in /> }.into_any(),
        },
    }
    }
}

#[component]
fn MainApp() -> impl IntoView {
    // Whose saved answers may be shown (see `offline::cached`).
    let me = expect_context::<auth::Session>().user.get_untracked().id;
    offline::claim_owner(me);
    spawn_local(offline::claim_cache(me));
    let app = App::new();
    provide_context(app);

    // Theme: `data-theme` on <html>, remembered per device.
    Effect::new(move |_| {
        let t = app.theme.get();
        if let Some(root) = document().document_element() {
            let _ = root.set_attribute("data-theme", t.as_str());
        }
        save_pref("theme", t.as_str());
    });
    // Follow the device's light/dark switch while the app is open.
    if let Ok(Some(mq)) = window().match_media("(prefers-color-scheme: dark)") {
        use wasm_bindgen::{JsCast, closure::Closure};
        let on_change =
            Closure::<dyn Fn()>::new(move || app.system_dark.set(state::system_prefers_dark()));
        let _ = mq.add_event_listener_with_callback("change", on_change.as_ref().unchecked_ref());
        on_change.forget();
    }

    // Initial load, live updates, shortcuts.
    app.reload_tree();
    app.load_ui();
    app.ai.load();
    // Reads the URL (list, view, open entry) and loads the first page.
    router::install(app);
    spawn_local(async move {
        if let Ok(s) = api::media_settings().await {
            app.proxy_images.set(s.proxy_images);
        }
    });
    sse::connect(app);
    desktop::install(app);
    appearance::install(app);
    reader_extras::install(app);
    keys::install(app);
    player::Player::install(app);
    components::integrations::reload(app);
    // Don't lose a settings change made just before closing or reloading.
    let _ = window_event_listener(leptos::ev::pagehide, move |_| app.flush_ui_save());

    let sidebar_w = RwSignal::new(
        load_pref("sidebar_w")
            .and_then(|v| v.parse().ok())
            .unwrap_or(272.0_f64),
    );
    let list_w = RwSignal::new(
        load_pref("list_w")
            .and_then(|v| v.parse().ok())
            .unwrap_or(400.0_f64),
    );

    view! {
        <div class="app"
            class:sidebar-hidden=move || app.ui.with(|u| u.sidebar_collapsed)
            class:wide=move || app.is_wide()
            class:has-player=move || app.player.track.with(|t| t.is_some())
            class:chat-fixed=move || app.ai.chat.get() == ai::ChatView::Panel && app.ai.settings.with(|s| s.panel_style == lumen_types::PanelStyle::Fixed)
            style:--chat-w=move || format!("{}px", app.ai.settings.with(|s| s.panel_width))
            data-pane=move || match app.focus.get() { Pane::Sidebar => "sidebar", Pane::List => "list", Pane::Reader => "reader" }
            style:--sidebar-w=move || format!("{}px", sidebar_w.get())
            style:--list-w=move || format!("{}px", list_w.get())>
            <Sidebar />
            <Resizer width=sidebar_w min=200.0 max=420.0 default=272.0 pref="sidebar_w" label=t("Resize sidebar (double-click to reset)") />
            <Timeline />
            // Wide lists take the reader's place; entries open in quick look.
            <Show when=move || !app.is_wide()>
                <Resizer width=list_w min=300.0 max=640.0 default=400.0 pref="list_w" label=t("Resize entry list (double-click to reset)") />
                <Reader />
            </Show>
            <Show when=move || !app.connected.get()>
                <div class="offline" role="status">{t("Reconnecting to the server…")}</div>
            </Show>
        </div>
        {move || match app.modal.get() {
            Modal::None => ().into_any(),
            Modal::Palette => view! { <Palette /> }.into_any(),
            Modal::AddFeed => view! { <AddFeed /> }.into_any(),
            Modal::Help => view! { <HelpDialog /> }.into_any(),
            Modal::Data => view! { <DataDialog /> }.into_any(),
            Modal::Settings(tab) => view! { <SettingsDialog tab=tab /> }.into_any(),
            Modal::EditFeed(id) => view! { <EditFeed id=id /> }.into_any(),
            Modal::EditFolder(id) => view! { <EditFolder id=id /> }.into_any(),
            Modal::MoveTo => view! { <MoveTo /> }.into_any(),
            Modal::Peek => view! { <PeekWindow /> }.into_any(),
            Modal::Rules => view! { <components::rules::RulesDialog /> }.into_any(),
            Modal::EditList(id) => view! { <components::collections::ListDialog id=id /> }.into_any(),
            Modal::EditInbox(id) => view! { <components::collections::InboxDialog id=id /> }.into_any(),
            Modal::EditSmart(id) => view! { <components::collections::SmartDialog id=id /> }.into_any(),
            Modal::FeedManager => view! { <components::feed_manager::FeedManager /> }.into_any(),
            Modal::Discover => view! { <components::discover::DiscoverDialog /> }.into_any(),
            Modal::Welcome => view! { <about::Welcome /> }.into_any(),
            Modal::ExternalLink => view! { <reader_extras::ExternalLinkDialog url=reader_extras::pending_url() /> }.into_any(),
        }}
        <components::chat::ChatPanel />
        <components::reader::SelectionBar />
        <components::integrations::SaveMenu />
        <CornerPlayer />
        <ExpandedPlayer />
        <Lightbox />
        <ContextMenu />
        <EntryMenu />
        <Toasts />
        <reader_extras::FindBar open=app.find_open />
        <ThemeToggle />
    }
}

/// Quick look: the reader in a window over the list.
#[component]
fn PeekWindow() -> impl IntoView {
    let app = state::app();
    view! {
        <div class="modal-backdrop peek-backdrop" on:click=move |ev| {
            if ev.target() == ev.current_target() { app.modal.set(Modal::None); }
        }>
            <div class="peek" role="dialog" aria-modal="true" aria-label=t("Quick look")>
                <Reader peek=true />
            </div>
        </div>
    }
}

/// Drag handle between panes (pointer events, keyboard-accessible).
#[component]
fn Resizer(
    width: RwSignal<f64>,
    min: f64,
    max: f64,
    default: f64,
    pref: &'static str,
    label: String,
) -> impl IntoView {
    let dragging = StoredValue::new(None::<(f64, f64)>); // (start x, start width)
    let on_down = move |ev: web_sys::PointerEvent| {
        use wasm_bindgen::JsCast;
        ev.prevent_default();
        if let Some(t) = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
        {
            let _ = t.set_pointer_capture(ev.pointer_id());
        }
        dragging.set_value(Some((ev.client_x() as f64, width.get_untracked())));
    };
    // With the layout on the right the panes sit right of their handles,
    // so dragging (or arrowing) right makes them narrower.
    let app = state::app();
    let dir = move || {
        if app.ui.with_untracked(|u| u.layout_side) == lumen_types::LayoutSide::Right {
            -1.0
        } else {
            1.0
        }
    };
    let on_move = move |ev: web_sys::PointerEvent| {
        if let Some((x0, w0)) = dragging.get_value() {
            width.set((w0 + dir() * (ev.client_x() as f64 - x0)).clamp(min, max));
        }
    };
    let on_up = move |_| {
        if dragging.get_value().is_some() {
            dragging.set_value(None);
            save_pref(pref, &width.get_untracked().round().to_string());
        }
    };
    view! {
        <div class="resizer" role="separator" aria-orientation="vertical" aria-label=label tabindex="0"
            aria-valuemin=min aria-valuemax=max aria-valuenow=move || width.get().round()
            on:pointerdown=on_down on:pointermove=on_move on:pointerup=on_up on:pointercancel=on_up
            on:dblclick=move |_| { width.set(default); save_pref(pref, &default.to_string()); }
            on:keydown=move |ev| {
                let step = dir() * if ev.shift_key() { 40.0 } else { 10.0 };
                match ev.key().as_str() {
                    "ArrowLeft" => width.update(|w| *w = (*w - step).clamp(min, max)),
                    "ArrowRight" => width.update(|w| *w = (*w + step).clamp(min, max)),
                    _ => return,
                }
                save_pref(pref, &width.get_untracked().round().to_string());
            }></div>
    }
}

#[component]
fn ThemeToggle() -> impl IntoView {
    let app = state::app();
    let next = move || app.theme.get().toggled(app.system_dark.get());
    let dark = move || app.theme.get().is_dark(app.system_dark.get());
    view! {
        <div class="corner">
            <button class="icon-btn small" title=t("Settings (⌘,)") aria-label=t("Settings")
                on:click=move |_| app.modal.set(Modal::Settings(SettingsTab::General))>
                <icons::Icon i=icons::I::Settings size=15 />
            </button>
            <button class="icon-btn small" title=t("Rules") aria-label=t("Rules")
                on:click=move |_| app.modal.set(Modal::Rules)>
                <icons::Icon i=icons::I::Bolt size=15 />
            </button>
            <button class="icon-btn small" title=t("Import / export OPML") aria-label=t("Import or export OPML")
                on:click=move |_| app.modal.set(Modal::Data)>
                <icons::Icon i=icons::I::Upload size=15 />
            </button>
            <button class="icon-btn small" title=move || tf!("Theme: {theme} (click to change)", theme = t(app.theme.get().as_str()))
                aria-label=move || if dark() { t("Switch to light theme") } else { t("Switch to dark theme") }
                on:click=move |_| app.theme.set(next())>
                {move || view! { <icons::Icon i=if dark() { icons::I::Moon } else { icons::I::Sun } size=15 /> }}
            </button>
            <button class="icon-btn small" title=t("Keyboard shortcuts (?)") aria-label=t("Keyboard shortcuts")
                on:click=move |_| app.modal.set(Modal::Help)>
                <icons::Icon i=icons::I::Keyboard size=15 />
            </button>
        </div>
    }
}
