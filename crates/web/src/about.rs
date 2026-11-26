//! About, "What's new", the first-run tour and the crash screen.

use leptos::{prelude::*, task::spawn_local};

use crate::{
    api,
    i18n::t,
    state::{App, Modal, SettingsTab},
    tf,
};

pub const REPO: &str = "https://github.com/S1ngularitarians/lumen";

/// Feeds offered on the first run (all public, general interest).
pub const STARTER: [(&str, &str); 8] = [
    ("Hacker News: front page", "https://hnrss.org/frontpage"),
    (
        "NASA Image of the Day",
        "https://www.nasa.gov/feeds/iotd-feed/",
    ),
    (
        "BBC News: World",
        "https://feeds.bbci.co.uk/news/world/rss.xml",
    ),
    (
        "Ars Technica",
        "https://feeds.arstechnica.com/arstechnica/index",
    ),
    ("The Verge", "https://www.theverge.com/rss/index.xml"),
    ("xkcd", "https://xkcd.com/atom.xml"),
    (
        "Smashing Magazine",
        "https://www.smashingmagazine.com/feed/",
    ),
    ("Rust Blog", "https://blog.rust-lang.org/feed.xml"),
];

/// Called once the account's UI settings have loaded: the first-run tour
/// for an empty library, and "What's new" after an upgrade.
pub fn after_ui_loaded(app: App) {
    spawn_local(async move {
        let version = api::health()
            .await
            .ok()
            .and_then(|h| h["version"].as_str().map(String::from))
            .unwrap_or_default();
        let (onboarded, seen, language) = app
            .ui
            .with_untracked(|u| (u.onboarded, u.seen_version.clone(), u.language.clone()));
        // The account's language follows you to new devices.
        if !language.is_empty() && language != crate::i18n::lang() {
            crate::i18n::switch(&language);
            return;
        }
        if !onboarded {
            let empty = api::tree()
                .await
                .is_ok_and(|t| t.feeds.is_empty() && t.folders.is_empty());
            if empty && app.modal.get_untracked() == Modal::None {
                app.modal.set(Modal::Welcome);
            } else {
                mark_quietly(app, |u| u.onboarded = true);
            }
        }
        if !version.is_empty() && seen != version {
            if !seen.is_empty() {
                let v = version.clone();
                app.toast_action(
                    tf!("Lumen was updated to {version}", version = v),
                    &t("What's new"),
                    move || {
                        crate::reader_extras::open_url(&format!("{REPO}/releases"));
                    },
                );
            }
            mark_quietly(app, move |u| u.seen_version = version.clone());
        }
    });
}

/// Record a bookkeeping flag without racing a change the user made just
/// before a reload: wait, re-read the settings from the server, change only
/// this field, and keep the page's copy in step.
fn mark_quietly(app: App, f: impl Fn(&mut lumen_types::UiSettings) + 'static) {
    spawn_local(async move {
        gloo_timers::future::TimeoutFuture::new(4_000).await;
        let Ok(mut fresh) = api::ui_settings().await else {
            return;
        };
        let before = fresh.clone();
        f(&mut fresh);
        if fresh != before && api::save_ui_settings(&fresh).await.is_ok() {
            app.ui.update(|u| f(u));
        }
    });
}

/// The first-run tour: look, starter feeds or OPML, reading style, AI.
#[component]
pub fn Welcome() -> impl IntoView {
    let app = crate::state::app();
    let step = RwSignal::new(0usize);
    let picked: RwSignal<Vec<usize>> = RwSignal::new(vec![]);
    let finish = move || {
        app.update_ui(|u| u.onboarded = true);
        app.modal.set(Modal::None);
        let urls: Vec<&str> = picked
            .get_untracked()
            .into_iter()
            .map(|i| STARTER[i].1)
            .collect();
        if !urls.is_empty() {
            let n = urls.len();
            spawn_local(async move {
                for u in urls {
                    let _ = api::subscribe(&lumen_types::SubscribeRequest {
                        url: u.to_string(),
                        ..Default::default()
                    })
                    .await;
                }
                app.reload_tree();
                app.reload_entries();
                app.toast(tf!("Subscribed to {n} feeds", n = n));
            });
        }
    };
    let style = move |s: &'static str| {
        app.update_ui(move |u| {
            u.mark_read_on_open = true;
            u.mark_read_on_scroll = s != "click";
            u.mark_read_on_render = s == "display";
        })
    };
    view! {
        <div class="modal-backdrop">
            <div class="modal welcome" role="dialog" aria-modal="true" aria-labelledby="welcome-title">
                {move || match step.get() {
                    0 => view! {
                        <h2 id="welcome-title">{t("Welcome to Lumen")}</h2>
                        <p class="muted">{t("A calm place for feeds, newsletters, podcasts and videos. Everything has a shortcut: press ⌘K for the command palette and ? for the list.")}</p>
                        <div class="row-buttons">
                            <button class="button" on:click=move |_| app.theme.set(crate::state::Theme::Light)>{t("Light")}</button>
                            <button class="button" on:click=move |_| app.theme.set(crate::state::Theme::Dark)>{t("Dark")}</button>
                            <button class="button" on:click=move |_| app.theme.set(crate::state::Theme::System)>{t("Match system")}</button>
                        </div>
                    }.into_any(),
                    1 => view! {
                        <h2 id="welcome-title">{t("Something to read")}</h2>
                        <p class="muted">{t("Pick a few to start with, or import the subscriptions you have elsewhere.")}</p>
                        <div class="starter-list">
                            {STARTER.iter().enumerate().map(|(i, (name, _))| view! {
                                <label class="check">
                                    <input type="checkbox" prop:checked=move || picked.with(|p| p.contains(&i))
                                        on:change=move |ev| { let on = event_target_checked(&ev); picked.update(|p| { p.retain(|x| *x != i); if on { p.push(i) } }) } />
                                    {*name}
                                </label>
                            }).collect_view()}
                        </div>
                        <button class="link" on:click=move |_| { app.update_ui(|u| u.onboarded = true); app.modal.set(Modal::Data) }>{t("Import an OPML file instead…")}</button>
                    }.into_any(),
                    2 => view! {
                        <h2 id="welcome-title">{t("How should things count as read?")}</h2>
                        <div class="choices">
                            <button class="button" on:click=move |_| { style("click"); step.set(3) }>{t("When I open them")}</button>
                            <button class="button" on:click=move |_| { style("scroll"); step.set(3) }>{t("Also when I scroll past")}</button>
                            <button class="button" on:click=move |_| { style("display"); step.set(3) }>{t("As soon as they've been on screen")}</button>
                        </div>
                        <p class="muted small">{t("You can change this in Settings › General.")}</p>
                    }.into_any(),
                    _ => view! {
                        <h2 id="welcome-title">{t("AI, if you want it")}</h2>
                        <p class="muted">{t("Summaries, translation and a chat about your feeds work with your own key or a local model. Nothing is sent anywhere until you add a provider.")}</p>
                        <button class="link" on:click=move |_| { finish(); app.modal.set(Modal::Settings(SettingsTab::Ai)) }>{t("Set up AI now")}</button>
                    }.into_any(),
                }}
                <div class="welcome-nav">
                    <span class="muted small">{move || tf!("{n} of {total}", n = step.get() + 1, total = 4)}</span>
                    <button class="button" on:click=move |_| finish()>{t("Skip")}</button>
                    <Show when=move || step.get() < 3 fallback=move || view! {
                        <button class="button primary" on:click=move |_| finish()>{t("Start reading")}</button>
                    }>
                        <button class="button primary" on:click=move |_| step.update(|s| *s += 1)>{t("Next")}</button>
                    </Show>
                </div>
            </div>
        </div>
    }
}

/// Settings › About.
#[component]
pub fn AboutTab() -> impl IntoView {
    let app = crate::state::app();
    let server = RwSignal::new(String::new());
    let desktop = RwSignal::new(None::<String>);
    spawn_local(async move {
        if let Ok(h) = api::health().await {
            server.set(h["version"].as_str().unwrap_or("").to_string());
        }
        if let Ok(i) = crate::desktop::invoke::<crate::desktop::DesktopInfo>(
            "desktop_info",
            serde_json::json!({}),
        )
        .await
        {
            desktop.set(Some(i.version));
        }
    });
    let diagnostics = move || {
        let ua = window().navigator().user_agent().unwrap_or_default();
        format!(
            "Lumen server {}\nDesktop app: {}\nBrowser: {ua}\nLanguage: {}\nScreen: {}x{}",
            server.get_untracked(),
            desktop.get_untracked().unwrap_or_else(|| "no".into()),
            window().navigator().language().unwrap_or_default(),
            window()
                .inner_width()
                .ok()
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0),
            window()
                .inner_height()
                .ok()
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0),
        )
    };
    view! {
        <section class="settings-section about">
            <div class="about-head"><span class="brand-mark" aria-hidden="true"></span><strong>"Lumen"</strong>
                <span class="muted">{move || tf!("version {version}", version = server.get())}</span></div>
            {move || desktop.get().map(|v| view! { <p class="muted small">{tf!("Desktop app {version}", version = v)}</p> })}
            <p class="muted small">{t("A self-hosted RSS reader. MIT or Apache-2.0. It contains no code, icons or branding from other readers.")}</p>
            <div class="row-buttons">
                <button class="button" on:click=move |_| crate::reader_extras::open_url(&format!("{REPO}/releases"))>{t("What's new")}</button>
                <button class="button" on:click=move |_| crate::reader_extras::open_url(REPO)>{t("Source code")}</button>
                <button class="button" on:click=move |_| crate::reader_extras::open_url(&format!("{REPO}/issues/new"))>{t("Report a problem")}</button>
                <button class="button" on:click=move |_| { crate::util::copy_to_clipboard(&diagnostics()); app.toast(t("Diagnostics copied")) }>{t("Copy diagnostics")}</button>
            </div>
        </section>
        <section class="settings-section">
            <h3>{t("Tips")}</h3>
            <ul class="tips">
                <li>{t("⌘K opens the command palette: every action and setting is in it.")}</li>
                <li>{t("J and K move through entries; Space scrolls the article; M toggles read; S stars.")}</li>
                <li>{t("Rules (the lightning button) can hide, star, rewrite or notify you about new entries.")}</li>
                <li>{t("Inboxes turn newsletters into feeds, by webhook or from a mailbox.")}</li>
                <li>{t("Select text in an article to highlight it, ask AI about it, or save a quote card.")}</li>
                <li>{t("Lists can be published as pages with their own RSS feed.")}</li>
            </ul>
            <button class="button" on:click=move |_| app.modal.set(Modal::Welcome)>{t("Show the welcome tour again")}</button>
        </section>
    }
}

/// Replace the page with a recovery screen when the app panics.
pub fn install_panic_screen() {
    std::panic::set_hook(Box::new(|info| {
        console_error_panic_hook::hook(info);
        let doc = document();
        let Some(body) = doc.body() else { return };
        if doc.get_element_by_id("lumen-crash").is_some() {
            return;
        }
        if let Ok(el) = doc.create_element("div") {
            el.set_id("lumen-crash");
            el.set_inner_html(&format!(
                "<div class=\"crash-card\"><h1>{}</h1>\
                 <p>{}</p>\
                 <pre>{}</pre>\
                 <p><a class=\"crash-reload\" href=\"/\">{}</a> \
                 <a href=\"{REPO}/issues/new\" target=\"_blank\" rel=\"noopener\">{}</a></p></div>",
                t("Something went wrong"),
                t(
                    "Lumen hit an error it couldn't recover from. Reloading usually fixes it; if it keeps happening, please report it with the details below.",
                ),
                info.to_string()
                    .replace('&', "&amp;")
                    .replace('<', "&lt;")
                    .replace('>', "&gt;"),
                t("Reload"),
                t("Report the problem"),
            ));
            let _ = body.append_child(&el);
        }
    }));
}
