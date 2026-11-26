//! Settings dialog. UI preferences apply instantly (saved server-side, so all
//! devices share them); fetch and media settings save explicitly because the
//! server validates them. Every section can be reset to defaults.

use leptos::{prelude::*, task::spawn_local};
use lumen_types::*;

use crate::tf;
use crate::{
    api,
    commands::{COMMANDS, Category},
    components::overlays::{DataPanel, ModalShell},
    i18n::t,
    icons::{I, Icon},
    state::{App, Modal, SettingsTab, Theme, app},
    util::relative_time,
};

/// Every setting by name, so the palette can jump to it.
pub const SETTINGS_INDEX: &[(&str, SettingsTab)] = &[
    ("Language", SettingsTab::General),
    ("Show unread only", SettingsTab::General),
    ("Group timeline by date", SettingsTab::General),
    ("Sort order (newest / oldest first)", SettingsTab::General),
    ("Mark as read when opening", SettingsTab::General),
    ("Mark as read when scrolling past", SettingsTab::General),
    ("Mark as read when hovering", SettingsTab::General),
    ("Show unread counts", SettingsTab::General),
    (
        "Hide subscriptions with nothing unread",
        SettingsTab::General,
    ),
    ("Group feeds by website", SettingsTab::General),
    ("Sort subscriptions", SettingsTab::General),
    ("Expand long social posts", SettingsTab::General),
    ("Autoplay videos and previews", SettingsTab::General),
    ("Show YouTube Shorts in Videos", SettingsTab::General),
    (
        "Episode transcripts (current line / full)",
        SettingsTab::General,
    ),
    ("Layout side (right / left)", SettingsTab::Appearance),
    ("Lists, inboxes and smart folders", SettingsTab::Collections),
    (
        "Mark social posts and pictures read once seen",
        SettingsTab::General,
    ),
    ("Customize view tabs (order, hide)", SettingsTab::Appearance),
    ("Wide mode", SettingsTab::Appearance),
    ("Pictures layout (masonry / grid)", SettingsTab::Appearance),
    ("Pictures: images only", SettingsTab::Appearance),
    ("Spotlight (highlight words)", SettingsTab::Appearance),
    ("Theme", SettingsTab::Appearance),
    ("Dim read entries", SettingsTab::Appearance),
    ("Show thumbnails", SettingsTab::Appearance),
    ("Thumbnail shape", SettingsTab::Appearance),
    ("Keep inline styles from feeds", SettingsTab::Appearance),
    ("Hide the subscriptions column", SettingsTab::Appearance),
    ("Refresh interval", SettingsTab::Feeds),
    ("Fetch concurrency", SettingsTab::Feeds),
    ("User agent", SettingsTab::Feeds),
    ("Proxy for feed requests", SettingsTab::Feeds),
    ("RSSHub instance", SettingsTab::Feeds),
    ("Delete old read entries (retention)", SettingsTab::Feeds),
    ("Feed health", SettingsTab::Feeds),
    (
        "Feed manager (bulk move, view, interval, unsubscribe)",
        SettingsTab::Feeds,
    ),
    ("Load images through Lumen's proxy", SettingsTab::Media),
    ("Image cache size", SettingsTab::Media),
    ("Image sizes and blur placeholders", SettingsTab::Media),
    (
        "Notification channels (ntfy, Gotify, Telegram, webhook)",
        SettingsTab::Notifications,
    ),
    (
        "Push notifications on this device",
        SettingsTab::Notifications,
    ),
    (
        "Integrations (Readwise, Instapaper, Notion, Obsidian…)",
        SettingsTab::Integrations,
    ),
    (
        "Custom integrations (HTTP, URL schemes)",
        SettingsTab::Integrations,
    ),
    (
        "Export or import integration settings",
        SettingsTab::Integrations,
    ),
    (
        "AI providers and API keys (OpenAI, Anthropic, Gemini, OpenRouter, Ollama)",
        SettingsTab::Ai,
    ),
    (
        "AI models for chat, summaries, translation, embeddings",
        SettingsTab::Ai,
    ),
    ("Summarize entries automatically", SettingsTab::Ai),
    ("Translate entries automatically", SettingsTab::Ai),
    ("AI output language", SettingsTab::Ai),
    ("AI chat panel style", SettingsTab::Ai),
    ("Personal prompt (about you)", SettingsTab::Ai),
    ("AI shortcuts", SettingsTab::Ai),
    ("AI token use", SettingsTab::Ai),
    ("Keyboard shortcuts", SettingsTab::Shortcuts),
    ("Import OPML", SettingsTab::Data),
    ("Export OPML", SettingsTab::Data),
    ("Compact database", SettingsTab::Data),
    ("Rebuild search index", SettingsTab::Data),
    ("Name and email", SettingsTab::Account),
    ("Change password", SettingsTab::Account),
    ("Sessions and API tokens", SettingsTab::Account),
    ("Sign out", SettingsTab::Account),
    ("Delete account", SettingsTab::Account),
    ("Users (add, disable, reset passwords)", SettingsTab::Users),
    ("Allow sign-up", SettingsTab::Users),
    ("About Lumen, version and diagnostics", SettingsTab::About),
    ("What's new", SettingsTab::About),
    ("Welcome tour", SettingsTab::About),
    ("Accent colour", SettingsTab::Appearance),
    ("Interface size and font", SettingsTab::Appearance),
    (
        "Article font, size, line height and colour",
        SettingsTab::Appearance,
    ),
    ("Date format", SettingsTab::Appearance),
    ("Code colouring", SettingsTab::Appearance),
    ("Reduce motion", SettingsTab::Appearance),
    ("Custom CSS", SettingsTab::Appearance),
    ("Reader toolbar buttons", SettingsTab::Appearance),
    (
        "Warn before opening links to other sites",
        SettingsTab::General,
    ),
    ("Rebind shortcuts", SettingsTab::Shortcuts),
    ("Download a backup", SettingsTab::Data),
    ("Empty the image cache", SettingsTab::Data),
    ("Reset this device", SettingsTab::Data),
];

#[component]
pub fn SettingsDialog(tab: SettingsTab) -> impl IntoView {
    let app = app();
    view! {
        <ModalShell title="Settings" wide=true>
            <div class="settings">
                <nav class="settings-tabs" role="tablist" aria-label=t("Settings sections")>
                    {SettingsTab::ALL.into_iter().filter(|tb| *tb != SettingsTab::Users || crate::auth::is_admin()).map(|tb| view! {
                        <button role="tab" class="settings-tab" class:active=move || matches!(app.modal.get(), Modal::Settings(x) if x == tb)
                            aria-selected=move || matches!(app.modal.get(), Modal::Settings(x) if x == tb).to_string()
                            on:click=move |_| app.modal.set(Modal::Settings(tb))>{t(tb.label())}</button>
                    }).collect_view()}
                </nav>
                <div class="settings-body" role="tabpanel">
                    {match tab {
                        SettingsTab::General => view! { <GeneralTab /> }.into_any(),
                        SettingsTab::Appearance => view! { <AppearanceTab /> }.into_any(),
                        SettingsTab::Feeds => view! { <FeedsTab /> }.into_any(),
                        SettingsTab::Collections => view! { <crate::components::collections::CollectionsTab /> }.into_any(),
                        SettingsTab::Media => view! { <MediaTab /> }.into_any(),
                        SettingsTab::Notifications => view! { <crate::components::channels::NotificationsTab /> }.into_any(),
                        SettingsTab::Integrations => view! { <crate::components::integrations::IntegrationsTab /> }.into_any(),
                        SettingsTab::Ai => view! { <crate::components::ai_settings::AiTab /> }.into_any(),
                        SettingsTab::Shortcuts => view! { <ShortcutsTab /> }.into_any(),
                        SettingsTab::Data => view! { <DataTab /> }.into_any(),
                        SettingsTab::Account => view! { <crate::auth::AccountTab /> }.into_any(),
                        SettingsTab::Users if crate::auth::is_admin() => view! { <crate::auth::UsersTab /> }.into_any(),
                        SettingsTab::Users => view! { <p class="muted">{t("Only an admin can manage users.")}</p> }.into_any(),
                        SettingsTab::About => view! { <crate::about::AboutTab /> }.into_any(),
                    }}
                </div>
            </div>
        </ModalShell>
    }
}

// ── Building blocks ─────────────────────────────────────────────────────────

#[component]
fn Toggle(
    label: String,
    #[prop(optional)] hint: String,
    get: Signal<bool>,
    set: Callback<bool>,
) -> impl IntoView {
    view! {
        <label class="setting">
            <span class="setting-text"><span>{label}</span>{(!hint.is_empty()).then(|| view! { <small>{hint}</small> })}</span>
            <input type="checkbox" class="switch" role="switch" prop:checked=move || get.get()
                on:change=move |ev| set.run(event_target_checked(&ev)) />
        </label>
    }
}

#[component]
fn Choice(
    label: String,
    #[prop(optional)] hint: String,
    options: Vec<(&'static str, &'static str)>,
    get: Signal<String>,
    set: Callback<String>,
) -> impl IntoView {
    view! {
        <label class="setting">
            <span class="setting-text"><span>{label}</span>{(!hint.is_empty()).then(|| view! { <small>{hint}</small> })}</span>
            <select on:change=move |ev| set.run(event_target_value(&ev))>
                {options.into_iter().map(|(v, l)| view! { <option value=v selected=move || get.get() == v>{t(l)}</option> }).collect_view()}
            </select>
        </label>
    }
}

/// Settings › Appearance: accent, scale, fonts, article typography, motion
/// and custom CSS.
#[component]
fn TypeAndColour() -> impl IntoView {
    let app = app();
    let text = move |f: fn(&UiSettings) -> String| Signal::derive(move || app.ui.with(f));
    let (rm_g, rm_s) = ui_toggle(app, |u| u.reduce_motion, |u, v| u.reduce_motion = v);
    let (pc_g, pc_s) = ui_toggle(app, |u| u.pointer_cursor, |u, v| u.pointer_cursor = v);
    let (mo_g, mo_s) = ui_toggle(app, |u| u.modal_overlay, |u, v| u.modal_overlay = v);
    let (ch_g, ch_s) = ui_toggle(app, |u| u.code_highlight, |u, v| u.code_highlight = v);
    let (ah_g, ah_s) = ui_toggle(
        app,
        |u| u.auto_hide_reader_header,
        |u, v| u.auto_hide_reader_header = v,
    );
    let css = RwSignal::new(app.ui.with_untracked(|u| u.custom_css.clone()));
    let font_options = |default: &'static str| {
        vec![
            ("", default),
            ("sans", "Sans-serif"),
            ("serif", "Serif"),
            ("mono", "Monospace"),
            ("custom", "Another font…"),
        ]
    };
    let font_choice = move |f: fn(&UiSettings) -> String| {
        Signal::derive(move || {
            let v = app.ui.with(f);
            if ["", "sans", "serif", "mono"].contains(&v.as_str()) {
                v
            } else {
                "custom".into()
            }
        })
    };
    view! {
        <section class="settings-section">
            <h3>{t("Colour and type")}</h3>
            <div class="setting">
                <span class="setting-text"><span>{t("Accent colour")}</span></span>
                <div class="accent-swatches" role="radiogroup" aria-label=t("Accent colour")>
                    <button class="accent-swatch" style="background:#0b7560" aria-label=t("Lumen green (default)") role="radio"
                        aria-checked=move || app.ui.with(|u| u.accent_color.is_empty()).to_string()
                        on:click=move |_| app.update_ui(|u| u.accent_color.clear())></button>
                    {crate::appearance::ACCENTS.iter().map(|(name, light, _)| {
                        let name = name.to_string();
                        let n2 = name.clone();
                        view! {
                            <button class="accent-swatch" style=format!("background:{light}") aria-label=t(&name) role="radio"
                                aria-checked=move || app.ui.with(|u| u.accent_color == n2).to_string()
                                on:click=move |_| { let n = name.clone(); app.update_ui(move |u| u.accent_color = n) }></button>
                        }
                    }).collect_view()}
                    <input type="color" aria-label=t("Custom accent colour")
                        prop:value=move || app.ui.with(|u| if u.accent_color.starts_with('#') { u.accent_color.clone() } else { "#0b7560".into() })
                        on:change=move |ev| { let v = event_target_value(&ev); app.update_ui(move |u| u.accent_color = v) } />
                </div>
            </div>
            <label class="setting">
                <span class="setting-text"><span>{t("Interface size")}</span></span>
                <select on:change=move |ev| { let v: f64 = event_target_value(&ev).parse().unwrap_or(1.0); app.update_ui(move |u| u.ui_scale = v) }>
                    {[(0.9, "Smaller"), (1.0, "Default"), (1.1, "Larger"), (1.2, "Largest")].into_iter().map(|(v, l)| view! {
                        <option value=v.to_string() selected=move || (app.ui.with(|u| u.ui_scale) - v).abs() < 0.01>{t(l)}</option>
                    }).collect_view()}
                </select>
            </label>
            <Choice label=t("Interface font") options=font_options("System font") get=font_choice(|u| u.ui_font.clone())
                set=Callback::new(move |v: String| if v != "custom" { app.update_ui(move |u| u.ui_font = v) } else { app.update_ui(|u| u.ui_font = "Helvetica Neue".into()) }) />
            <Show when=move || font_choice(|u| u.ui_font.clone()).get() == "custom">
                <TextField label=t("Interface font name") placeholder=t("e.g. IBM Plex Sans") get=text(|u| u.ui_font.clone())
                    set=Callback::new(move |v: String| app.update_ui(move |u| u.ui_font = v.trim().to_string())) />
            </Show>
        </section>
        <section class="settings-section">
            <h3>{t("Articles")}</h3>
            <Choice label=t("Article font") options=font_options("Reading serif (default)") get=font_choice(|u| u.reader_font.clone())
                set=Callback::new(move |v: String| if v != "custom" { app.update_ui(move |u| u.reader_font = v) } else { app.update_ui(|u| u.reader_font = "Charter".into()) }) />
            <Show when=move || font_choice(|u| u.reader_font.clone()).get() == "custom">
                <TextField label=t("Article font name") placeholder=t("e.g. Literata") get=text(|u| u.reader_font.clone())
                    set=Callback::new(move |v: String| app.update_ui(move |u| u.reader_font = v.trim().to_string())) />
            </Show>
            <label class="setting">
                <span class="setting-text"><span>{t("Text size")}</span><small>{move || tf!("{size} px", size = app.ui.with(|u| u.reader_font_size))}</small></span>
                <input type="range" min="14" max="26" step="1" prop:value=move || app.ui.with(|u| u.reader_font_size).to_string()
                    on:input=move |ev| { if let Ok(v) = event_target_value(&ev).parse::<u32>() { app.update_ui(move |u| u.reader_font_size = v) } } />
            </label>
            <Choice label=t("Line height")
                options=vec![("1.25", "Tight"), ("1.4", "Snug"), ("1.55", "Normal"), ("1.68", "Relaxed (default)"), ("2", "Loose")]
                get=Signal::derive(move || { let v = app.ui.with(|u| u.reader_line_height); [1.25, 1.4, 1.55, 1.68, 2.0].into_iter().min_by(|a, b| (a - v).abs().total_cmp(&(b - v).abs())).map(|x| if x == 2.0 { "2".to_string() } else { x.to_string() }).unwrap_or_default() })
                set=Callback::new(move |v: String| { let v: f64 = v.parse().unwrap_or(1.68); app.update_ui(move |u| u.reader_line_height = v) }) />
            <Choice label=t("Reading width")
                hint=t("How wide articles are in the reader; the title, images and text all follow. Small windows and phones always fit the screen.")
                options=vec![("standard", "Standard (default)"), ("wide", "Wide"), ("wider", "Wider"), ("full", "Full width")]
                get=Signal::derive(move || app.ui.with(|u| u.reader_width.as_str().to_string()))
                set=Callback::new(move |v: String| app.update_ui(move |u| u.reader_width = ReaderWidth::parse(&v))) />
            <Choice label=t("Text colour")
                options=vec![("default", "Default"), ("high_contrast", "High contrast"), ("soft", "Soft"), ("warm", "Warm")]
                get=text(|u| u.reader_text_color.clone())
                set=Callback::new(move |v: String| app.update_ui(move |u| u.reader_text_color = v)) />
            <Choice label=t("Dates")
                options=vec![("", "Relative and local (default)"), ("ymd", "2026-11-25 14:30"), ("dmy", "25/11/2026 14:30"), ("mdy", "11/25/2026 14:30")]
                get=text(|u| u.date_format.clone())
                set=Callback::new(move |v: String| app.update_ui(move |u| u.date_format = v)) />
            <Toggle label=t("Colour code blocks") get=ch_g set=ch_s />
            <Toggle label=t("Hide the article header while scrolling") get=ah_g set=ah_s />
        </section>
        <section class="settings-section">
            <h3>{t("Interface")}</h3>
            <Toggle label=t("Reduce motion") hint=t("Turns off animations; your system's setting is always honoured.") get=rm_g set=rm_s />
            <Toggle label=t("Hand cursor on clickable things") get=pc_g set=pc_s />
            <Toggle label=t("Dim the page behind dialogs") get=mo_g set=mo_s />
        </section>
        <section class="settings-section">
            <h3>{t("Reader toolbar")}</h3>
            <p class="muted small">{t("Hidden buttons stay available in the command palette (⌘K) and through their shortcuts.")}</p>
            <div class="toolbar-choices">
                {crate::appearance::TOOLBAR.iter().map(|(id, label)| {
                    let id = id.to_string();
                    let i2 = id.clone();
                    view! {
                        <label class="check">
                            <input type="checkbox" prop:checked=move || app.ui.with(|u| !u.toolbar_hidden.contains(&i2))
                                on:change=move |ev| {
                                    let show = event_target_checked(&ev);
                                    let id = id.clone();
                                    app.update_ui(move |u| { u.toolbar_hidden.retain(|x| *x != id); if !show { u.toolbar_hidden.push(id) } });
                                } />
                            {t(label)}
                        </label>
                    }
                }).collect_view()}
            </div>
        </section>
        <section class="settings-section">
            <h3>{t("Custom CSS")}</h3>
            <p class="muted small">{t("Applied to the whole app as you type. Articles are inside .prose, e.g. .prose p { text-align: justify }.")}</p>
            <textarea class="css-editor" spellcheck="false" aria-label=t("Custom CSS") prop:value=move || css.get()
                on:input=move |ev| {
                    let v = event_target_value(&ev);
                    css.set(v.clone());
                    app.update_ui(move |u| u.custom_css = v);
                }></textarea>
        </section>
    }
}

fn section_reset(
    app: App,
    group: &'static str,
    after: impl Fn(serde_json::Value) + Send + Sync + 'static,
) {
    spawn_local(async move {
        match api::reset_settings(group).await {
            Ok(v) => {
                after(v);
                app.toast(t("Restored the defaults"));
            }
            Err(e) => app.error(tf!("Couldn't reset: {error}", error = e)),
        }
    });
}

fn ui_toggle(
    app: App,
    f: fn(&UiSettings) -> bool,
    g: fn(&mut UiSettings, bool),
) -> (Signal<bool>, Callback<bool>) {
    (
        Signal::derive(move || app.ui.with(f)),
        Callback::new(move |v| app.update_ui(|u| g(u, v))),
    )
}

// ── Tabs ────────────────────────────────────────────────────────────────────

#[component]
fn GeneralTab() -> impl IntoView {
    let app = app();
    let (unread_get, _) = ui_toggle(app, |u| u.unread_only, |u, v| u.unread_only = v);
    let (gd_g, gd_s) = ui_toggle(app, |u| u.group_by_date, |u, v| u.group_by_date = v);
    let (open_g, open_s) = ui_toggle(app, |u| u.mark_read_on_open, |u, v| u.mark_read_on_open = v);
    let (scroll_g, scroll_s) = ui_toggle(
        app,
        |u| u.mark_read_on_scroll,
        |u, v| u.mark_read_on_scroll = v,
    );
    let (hover_g, hover_s) = ui_toggle(
        app,
        |u| u.mark_read_on_hover,
        |u, v| u.mark_read_on_hover = v,
    );
    let (counts_g, counts_s) = ui_toggle(
        app,
        |u| u.show_unread_counts,
        |u, v| u.show_unread_counts = v,
    );
    let (hide_g, hide_s) = ui_toggle(
        app,
        |u| u.hide_read_subscriptions,
        |u, v| u.hide_read_subscriptions = v,
    );
    let (site_g, site_s) = ui_toggle(app, |u| u.group_by_site, |u, v| u.group_by_site = v);
    let (exp_g, exp_s) = ui_toggle(
        app,
        |u| u.auto_expand_long_social,
        |u, v| u.auto_expand_long_social = v,
    );
    let (ap_g, ap_s) = ui_toggle(app, |u| u.autoplay_video, |u, v| u.autoplay_video = v);
    let shorts_g = Signal::derive(move || app.ui.with(|u| u.show_shorts));
    let shorts_s = Callback::new(move |v: bool| app.set_show_shorts(v));
    let (rn_g, rn_s) = ui_toggle(
        app,
        |u| u.mark_read_on_render,
        |u, v| u.mark_read_on_render = v,
    );
    view! {
        <section class="settings-section">
            <h3>{t("Language")}</h3>
            <label class="setting">
                <span class="setting-text"><span>{t("Language")}</span><small>{t("Translations of the interface; articles stay as they are.")}</small></span>
                <select on:change=move |ev| {
                    let code = event_target_value(&ev);
                    let mut ui = app.ui.get_untracked();
                    ui.language = code.clone();
                    spawn_local(async move {
                        let _ = api::save_ui_settings(&ui).await;
                        crate::i18n::switch(&code);
                    });
                }>
                    {crate::i18n::LANGUAGES.into_iter().map(|(code, name)| view! {
                        <option value=code selected=move || crate::i18n::lang() == code>{name}</option>
                    }).collect_view()}
                </select>
            </label>
        </section>
        <section class="settings-section">
            <h3>{t("Timeline")}</h3>
            <Toggle label=t("Show unread only") hint=t("Also the All / Unread switch above the list (U).")
                get=unread_get set=Callback::new(move |v| app.set_unread_only(v)) />
            <Toggle label=t("Group by date") hint=t("Today, Yesterday, then by day.") get=gd_g set=gd_s />
            <Choice label=t("Sort order") hint=t("Folders can override this.")
                options=vec![("newest", "Newest first"), ("oldest", "Oldest first")]
                get=Signal::derive(move || if app.ui.with(|u| u.sort) == SortOrder::Oldest { "oldest".into() } else { "newest".into() })
                set=Callback::new(move |v: String| {
                    app.update_ui(|u| u.sort = if v == "oldest" { SortOrder::Oldest } else { SortOrder::Newest });
                    app.reload_entries();
                }) />
            <Toggle label=t("Expand long social posts") hint=t("Otherwise long posts are clamped with “Show more”.") get=exp_g set=exp_s />
            <Toggle label=t("Warn before opening links to other sites") hint=t("With an “Always trust” choice per site.")
                get=Signal::derive(move || app.ui.with(|u| u.external_link_warning))
                set=Callback::new(move |v| app.update_ui(move |u| u.external_link_warning = v)) />
            <Show when=move || app.ui.with(|u| u.external_link_warning && !u.trusted_domains.is_empty())>
                <div class="setting stacked">
                    <span class="setting-text"><span>{t("Trusted sites")}</span></span>
                    <div class="row-buttons">
                        {move || app.ui.with(|u| u.trusted_domains.clone()).into_iter().map(|d| {
                            let d2 = d.clone();
                            view! { <button class="pill" title=t("Remove") on:click=move |_| { let d = d2.clone(); app.update_ui(move |u| u.trusted_domains.retain(|x| *x != d)) }>{d}" ×"</button> }
                        }).collect_view()}
                    </div>
                </div>
            </Show>
            <Toggle label=t("Autoplay videos") hint=t("Hover previews in Videos, and players start on open.") get=ap_g set=ap_s />
            <Toggle label=t("Show YouTube Shorts") hint=t("Short vertical videos in the Videos view. Also the Shorts button above the list.") get=shorts_g set=shorts_s />
            <Choice label=t("Episode transcripts")
                options=vec![("line", "Current line"), ("full", "Full transcript")]
                get=Signal::derive(move || if app.ui.with(|u| u.transcript_mode) == TranscriptMode::Full { "full".into() } else { "line".into() })
                set=Callback::new(move |v: String| app.update_ui(|u| u.transcript_mode = if v == "full" { TranscriptMode::Full } else { TranscriptMode::Line })) />
        </section>
        <section class="settings-section">
            <h3>{t("Mark as read")}</h3>
            <Toggle label=t("When opening an entry") get=open_g set=open_s />
            <Toggle label=t("When scrolling past it in the list") get=scroll_g set=scroll_s />
            <Toggle label=t("Social posts and pictures once they've been on screen") hint=t("Each item counts as read after it was fully visible for a moment.") get=rn_g set=rn_s />
            <Toggle label=t("When hovering over it") hint=t("After a short pause.") get=hover_g set=hover_s />
            <Show when=move || app.ui.with(|u| u.mark_read_on_hover)>
                <label class="setting">
                    <span class="setting-text"><span>{t("Hover delay")}</span><small>{t("Milliseconds")}</small></span>
                    <input type="number" min="0" max="10000" step="100" prop:value=move || app.ui.with(|u| u.hover_delay_ms).to_string()
                        on:change=move |ev| { if let Ok(v) = event_target_value(&ev).parse::<u32>() { app.update_ui(|u| u.hover_delay_ms = v.min(10_000)) } } />
                </label>
            </Show>
        </section>
        <section class="settings-section">
            <h3>{t("Subscriptions")}</h3>
            <Toggle label=t("Show unread counts") hint=t("Folder counts include their sub-folders.") get=counts_g set=counts_s />
            <Toggle label=t("Hide subscriptions with nothing unread") hint=t("Only while “Unread” is on.") get=hide_g set=hide_s />
            <Toggle label=t("Group feeds by website") hint=t("Feeds from the same site sit together inside a folder.") get=site_g set=site_s />
            <Choice label=t("Sort subscriptions")
                options=vec![("manual", "My order (drag to arrange)"), ("name_asc", "Name A–Z"), ("name_desc", "Name Z–A"), ("unread_desc", "Most unread first"), ("unread_asc", "Least unread first")]
                get=Signal::derive(move || serde_json::to_value(app.ui.with(|u| u.subscription_sort)).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default())
                set=Callback::new(move |v: String| if let Ok(s) = serde_json::from_value::<SubscriptionSort>(serde_json::Value::String(v)) { app.update_ui(|u| u.subscription_sort = s) }) />
        </section>
        <div class="settings-actions">
            <button class="button" on:click=move |_| section_reset(app, "ui", move |v| {
                if let Ok(ui) = serde_json::from_value::<UiSettings>(v) {
                    app.unread_only.set(ui.unread_only);
                    app.ui.set(ui);
                    app.reload_entries();
                }
            })>{t("Reset reader preferences")}</button>
        </div>
        {crate::desktop::is_desktop().then(|| view! { <crate::desktop::DesktopSection /> })}
    }
}

#[component]
fn AppearanceTab() -> impl IntoView {
    let app = app();
    let (dim_g, dim_s) = ui_toggle(app, |u| u.dim_read, |u, v| u.dim_read = v);
    let (th_g, th_s) = ui_toggle(app, |u| u.show_thumbnails, |u, v| u.show_thumbnails = v);
    let (st_g, st_s) = ui_toggle(
        app,
        |u| u.render_inline_styles,
        |u, v| u.render_inline_styles = v,
    );
    let (sb_g, sb_s) = ui_toggle(app, |u| u.sidebar_collapsed, |u, v| u.sidebar_collapsed = v);
    let (wide_g, wide_s) = ui_toggle(app, |u| u.wide_mode, |u, v| u.wide_mode = v);
    let (io_g, io_s) = ui_toggle(
        app,
        |u| u.pictures_image_only,
        |u, v| u.pictures_image_only = v,
    );
    view! {
        <section class="settings-section">
            <h3>{t("Look")}</h3>
            <Choice label=t("Theme") hint=t("Remembered on this device.")
                options=vec![("system", "Match system"), ("light", "Light"), ("dark", "Dark")]
                get=Signal::derive(move || app.theme.get().as_str().to_string())
                set=Callback::new(move |v: String| app.theme.set(match v.as_str() { "light" => Theme::Light, "dark" => Theme::Dark, _ => Theme::System })) />
            <Choice label=t("Layout side") hint=t("Where the sidebar, toolbars and corner tools sit. Text always reads left to right.")
                options=vec![("right", "Right"), ("left", "Left")]
                get=Signal::derive(move || app.ui.with(|u| u.layout_side.as_str().to_string()))
                set=Callback::new(move |v: String| app.update_ui(|u| u.layout_side = if v == "left" { LayoutSide::Left } else { LayoutSide::Right })) />
            <Toggle label=t("Dim read entries") get=dim_g set=dim_s />
            <Toggle label=t("Show thumbnails") get=th_g set=th_s />
            <Choice label=t("Thumbnail shape")
                options=vec![("square", "Square"), ("original", "Original proportions")]
                get=Signal::derive(move || if app.ui.with(|u| u.thumbnail_ratio) == ThumbnailRatio::Original { "original".into() } else { "square".into() })
                set=Callback::new(move |v: String| app.update_ui(|u| u.thumbnail_ratio = if v == "original" { ThumbnailRatio::Original } else { ThumbnailRatio::Square })) />
            <Toggle label=t("Keep inline styles from feeds") hint=t("Colours and alignment from the source, filtered for safety.") get=st_g set=st_s />
            <Toggle label=t("Hide the subscriptions column") hint="⌘B".to_string() get=sb_g set=sb_s />
        </section>
        <TypeAndColour />
        <section class="settings-section">
            <h3>{t("Views")}</h3>
            <Toggle label=t("Wide mode") hint=t("The list uses the reader's space in every view and entries open in quick look. Pictures and Videos always work this way.")
                get=wide_g set=wide_s />
            <Choice label=t("Pictures layout") hint=t("Folders can override this.")
                options=vec![("masonry", "Masonry"), ("grid", "Square grid")]
                get=Signal::derive(move || if app.ui.with(|u| u.pictures_masonry) { "masonry".into() } else { "grid".into() })
                set=Callback::new(move |v: String| app.update_ui(|u| u.pictures_masonry = v == "masonry")) />
            <Toggle label=t("Pictures: images only") hint=t("Hide titles under pictures.") get=io_g set=io_s />
            <div class="setting stacked">
                <span class="setting-text"><span>{t("View tabs")}</span><small>{t("Order and visibility of the tabs above the subscriptions. Number keys follow this order.")}</small></span>
                <ViewTabsEditor />
            </div>
        </section>
        <SpotlightEditor />
    }
}

/// Spotlight rules: highlight words or patterns everywhere.
#[component]
fn SpotlightEditor() -> impl IntoView {
    let app = app();
    let regen = RwSignal::new(0u32);
    let edit = move |i: usize, f: Box<dyn FnOnce(&mut Spotlight)>| {
        app.update_ui(|u| {
            if let Some(r) = u.spotlights.get_mut(i) {
                f(r);
            }
        });
    };
    type Change = Box<dyn FnOnce(&mut Vec<Spotlight>)>;
    let restructure = move |f: Change| {
        app.update_ui(|u| f(&mut u.spotlights));
        regen.update(|g| *g += 1);
        app.reload_entries();
    };
    view! {
        <section class="settings-section">
            <h3>{t("Spotlight")} <button class="link" on:click=move |_| restructure(Box::new(|v| v.push(Spotlight::default())))>{t("+ Add")}</button></h3>
            <p class="muted">{t("Highlight words or patterns in lists and articles. Rules higher up win when they overlap.")}</p>
            {move || {
                regen.get();
                let rules = app.ui.with_untracked(|u| u.spotlights.clone());
                let n = rules.len();
                rules.into_iter().enumerate().map(|(i, r)| {
                    let err = RwSignal::new(crate::spotlight::validate(&r).err());
                    let up_off = i == 0;
                    let down_off = i + 1 >= n;
                    view! {
                        <div class="spot-rule">
                            <input type="checkbox" class="switch" role="switch" aria-label=t("Enabled") prop:checked=r.enabled
                                on:change=move |ev| { let v = event_target_checked(&ev); edit(i, Box::new(move |r| r.enabled = v)); } />
                            <input type="text" class="spot-pattern" placeholder=t("word or pattern") aria-label=t("Pattern") prop:value=r.pattern.clone()
                                on:change=move |ev| {
                                    let v = event_target_value(&ev);
                                    edit(i, Box::new(move |r| r.pattern = v));
                                    err.set(app.ui.with_untracked(|u| u.spotlights.get(i).and_then(|r| crate::spotlight::validate(r).err())));
                                    app.reload_entries();
                                } />
                            <select aria-label=t("Type") on:change=move |ev| { let v = event_target_value(&ev) == "regex"; edit(i, Box::new(move |r| r.regex = v)); err.set(app.ui.with_untracked(|u| u.spotlights.get(i).and_then(|r| crate::spotlight::validate(r).err()))); }>
                                <option value="keyword" selected=!r.regex>{t("Keyword")}</option>
                                <option value="regex" selected=r.regex>{t("Regex")}</option>
                            </select>
                            <label class="radio" title=t("Case sensitive")><input type="checkbox" prop:checked=r.case_sensitive
                                on:change=move |ev| { let v = event_target_checked(&ev); edit(i, Box::new(move |r| r.case_sensitive = v)); } />"Aa"</label>
                            <div class="swatches" role="radiogroup" aria-label=t("Colour")>
                                {crate::spotlight::COLORS.iter().map(|c| {
                                    let c = c.to_string();
                                    let (c2, c3) = (c.clone(), c.clone());
                                    let on = r.color == c;
                                    view! { <button class="swatch small" role="radio" aria-checked=on.to_string() aria-label=tf!("Colour {colour}", colour = c) style:background=c.clone()
                                        on:click=move |_| { let c = c2.clone(); restructure(Box::new(move |v| if let Some(r) = v.get_mut(i) { r.color = c; })); }></button> }
                                        .attr("title", c3)
                                }).collect_view()}
                                <input type="color" aria-label=t("Custom colour") prop:value=r.color.clone()
                                    on:change=move |ev| { let v = event_target_value(&ev); restructure(Box::new(move |s| if let Some(r) = s.get_mut(i) { r.color = v; })); } />
                            </div>
                            <button class="icon-btn small" aria-label=t("Move up") disabled=up_off on:click=move |_| restructure(Box::new(move |v| v.swap(i, i - 1)))><span class="rot-90"><Icon i=I::Back size=14 /></span></button>
                            <button class="icon-btn small" aria-label=t("Move down") disabled=down_off on:click=move |_| restructure(Box::new(move |v| v.swap(i, i + 1)))><span class="rot-270"><Icon i=I::Back size=14 /></span></button>
                            <button class="icon-btn small" aria-label=t("Delete rule") on:click=move |_| restructure(Box::new(move |v| { v.remove(i); }))><Icon i=I::Trash size=14 /></button>
                            {move || err.get().map(|e| view! { <p class="error spot-error">{tf!("Invalid regex: {error}", error = e)}</p> })}
                        </div>
                    }
                }).collect_view()
            }}
            <p class="spot-preview">{t("Preview:")}" "{move || {
                app.ui.track();
                view! { <crate::spotlight::Spot text=t("Rust 2.0 release notes: async closures, faster builds and a new edition") /> }
            }}</p>
        </section>
    }
}

/// Reorder and hide view tabs. Articles stays first and visible.
#[component]
fn ViewTabsEditor() -> impl IntoView {
    let app = app();
    let swap = move |i: usize, j: usize| {
        app.update_ui(|u| {
            let mut order = u.ordered_views();
            if i < order.len() && j < order.len() {
                order.swap(i, j);
            }
            u.view_order = order;
        });
    };
    view! {
        <ol class="view-tabs-editor" role="list">
            {move || {
                let (order, hidden) = app.ui.with(|u| (u.ordered_views(), u.hidden_views.clone()));
                let n = order.len();
                order.into_iter().enumerate().map(|(i, v)| {
                    let is_hidden = hidden.contains(&v);
                    let fixed = i == 0;
                    let up_off = i <= 1;
                    let down_off = i + 1 >= n;
                    view! {
                        <li class:hidden-view=is_hidden>
                            <span class="vt-icon"><Icon i=crate::icons::view_icon(v) size=16 /></span>
                            <span class="vt-name">{t(v.label())}</span>
                            {if fixed {
                                view! { <small class="muted">{t("Always first")}</small> }.into_any()
                            } else {
                                view! {
                                    <button class="icon-btn small" title=t("Move up") aria-label=tf!("Move {view} up", view = t(v.label()))
                                        disabled=up_off on:click=move |_| swap(i, i - 1)>
                                        <span class="rot-90"><Icon i=I::Back size=14 /></span>
                                    </button>
                                    <button class="icon-btn small" title=t("Move down") aria-label=tf!("Move {view} down", view = t(v.label()))
                                        disabled=down_off on:click=move |_| swap(i, i + 1)>
                                        <span class="rot-270"><Icon i=I::Back size=14 /></span>
                                    </button>
                                    <input type="checkbox" class="switch" role="switch" aria-label=tf!("Show {view}", view = t(v.label()))
                                        prop:checked=!is_hidden
                                        on:change=move |ev| {
                                            let show = event_target_checked(&ev);
                                            app.update_ui(|u| {
                                                u.hidden_views.retain(|x| *x != v);
                                                if !show { u.hidden_views.push(v); }
                                            });
                                            if !show && app.view.get_untracked() == v {
                                                app.set_view(ViewType::Articles);
                                            }
                                        } />
                                }.into_any()
                            }}
                        </li>
                    }
                }).collect_view()
            }}
        </ol>
    }
}

#[component]
fn FeedsTab() -> impl IntoView {
    let app = app();
    let s: RwSignal<Option<FetchSettings>> = RwSignal::new(None);
    let broken: RwSignal<Vec<Feed>> = RwSignal::new(vec![]);
    spawn_local(async move {
        if crate::auth::is_admin()
            && let Ok(v) = api::fetch_settings().await
        {
            s.set(Some(v));
        }
        if let Ok(b) = api::feed_health().await {
            broken.set(b);
        }
    });
    let save = move |_| {
        let Some(v) = s.get_untracked() else { return };
        spawn_local(async move {
            match api::save_fetch_settings(&v).await {
                Ok(saved) => {
                    s.set(Some(saved));
                    app.toast(t("Saved"));
                }
                Err(e) => app.error(e.message),
            }
        });
    };
    let mins = move |f: fn(&FetchSettings) -> i64| {
        move || {
            s.with(|x| {
                x.as_ref()
                    .map(|x| (f(x) / 60).to_string())
                    .unwrap_or_default()
            })
        }
    };
    let admin = crate::auth::is_admin();
    view! {
        {(!admin).then(|| view! { <p class="muted small">{t("Refresh limits, the network and storage are server-wide settings an admin manages.")}</p> })}
        <Show when=move || admin && s.with(|x| x.is_some()) fallback=move || view! { {admin.then(|| view! { <p class="muted">{t("Loading…")}</p> })} }>
            <section class="settings-section">
                <h3>{t("Refreshing")}</h3>
                <p class="muted small">{t("Lumen checks each feed on its own schedule: about four times per typical gap between its posts, within these limits. Feeds and folders can set their own interval.")}</p>
                <NumberField label=t("Default interval") unit=t("minutes") get=Signal::derive(mins(|x| x.default_interval_secs))
                    set=Callback::new(move |v: i64| s.update(|x| if let Some(x) = x { x.default_interval_secs = v * 60 })) />
                <NumberField label=t("Shortest interval") unit=t("minutes") get=Signal::derive(mins(|x| x.min_interval_secs))
                    set=Callback::new(move |v: i64| s.update(|x| if let Some(x) = x { x.min_interval_secs = v * 60 })) />
                <NumberField label=t("Longest interval") unit=t("minutes") get=Signal::derive(mins(|x| x.max_interval_secs))
                    set=Callback::new(move |v: i64| s.update(|x| if let Some(x) = x { x.max_interval_secs = v * 60 })) />
                <NumberField label=t("Feeds fetched at once") unit=String::new() get=Signal::derive(move || s.with(|x| x.as_ref().map(|x| x.concurrency.to_string()).unwrap_or_default()))
                    set=Callback::new(move |v: i64| s.update(|x| if let Some(x) = x { x.concurrency = v.max(1) as usize })) />
                <NumberField label=t("Requests per website at once") unit=String::new() get=Signal::derive(move || s.with(|x| x.as_ref().map(|x| x.per_host_concurrency.to_string()).unwrap_or_default()))
                    set=Callback::new(move |v: i64| s.update(|x| if let Some(x) = x { x.per_host_concurrency = v.max(1) as usize })) />
                <NumberField label=t("Request timeout") unit=t("seconds") get=Signal::derive(move || s.with(|x| x.as_ref().map(|x| x.request_timeout_secs.to_string()).unwrap_or_default()))
                    set=Callback::new(move |v: i64| s.update(|x| if let Some(x) = x { x.request_timeout_secs = v.max(5) as u64 })) />
            </section>
            <section class="settings-section">
                <h3>{t("Network")}</h3>
                <TextField label=t("RSSHub instance") placeholder="https://rsshub.app".to_string()
                    get=Signal::derive(move || s.with(|x| x.as_ref().map(|x| x.rsshub_url.clone()).unwrap_or_default()))
                    set=Callback::new(move |v: String| s.update(|x| if let Some(x) = x { x.rsshub_url = v })) />
                <TextField label=t("RSSHub access key") placeholder=t("only for instances with ACCESS_KEY set")
                    get=Signal::derive(move || s.with(|x| x.as_ref().and_then(|x| x.rsshub_key.clone()).unwrap_or_default()))
                    set=Callback::new(move |v: String| s.update(|x| if let Some(x) = x { x.rsshub_key = (!v.trim().is_empty()).then_some(v) })) />
                <div class="setting stacked">
                    <span class="setting-text"><span>{t("Fallback instances")}</span>
                        <small>{t("Tried in order when the instance above fails. Leave empty to use only that one.")}</small></span>
                    {move || s.with(|x| x.as_ref().map(|x| x.rsshub_fallbacks.clone()).unwrap_or_default()).into_iter().enumerate().map(|(i, inst)| view! {
                        <div class="cond rewrite">
                            <input type="url" placeholder="https://rsshub.example.com" prop:value=inst.url.clone() aria-label=t("Instance address")
                                on:change=move |ev| { let v = event_target_value(&ev); s.update(|x| if let Some(f) = x.as_mut().and_then(|x| x.rsshub_fallbacks.get_mut(i)) { f.url = v; }); } />
                            <input type="text" placeholder=t("access key (optional)") prop:value=inst.key.clone().unwrap_or_default() aria-label=t("Access key")
                                on:change=move |ev| { let v = event_target_value(&ev); s.update(|x| if let Some(f) = x.as_mut().and_then(|x| x.rsshub_fallbacks.get_mut(i)) { f.key = (!v.trim().is_empty()).then_some(v); }); } />
                            <button class="icon-btn small" aria-label=t("Remove instance") on:click=move |_| s.update(|x| if let Some(x) = x.as_mut().filter(|x| i < x.rsshub_fallbacks.len()) { x.rsshub_fallbacks.remove(i); })>
                                <Icon i=I::X size=14 />
                            </button>
                        </div>
                    }).collect_view()}
                    <button class="link" on:click=move |_| s.update(|x| if let Some(x) = x { x.rsshub_fallbacks.push(RsshubInstance::default()); })>{t("+ Add a fallback instance")}</button>
                </div>
                <button class="button" on:click=move |_| app.modal.set(Modal::Discover)>{t("Browse RSSHub routes…")}</button>
                <TextField label=t("User agent") placeholder=t("Lumen's own")
                    get=Signal::derive(move || s.with(|x| x.as_ref().and_then(|x| x.user_agent.clone()).unwrap_or_default()))
                    set=Callback::new(move |v: String| s.update(|x| if let Some(x) = x { x.user_agent = (!v.trim().is_empty()).then_some(v) })) />
                <TextField label=t("Proxy") placeholder=t("http://, https:// or socks5:// (empty for none)")
                    get=Signal::derive(move || s.with(|x| x.as_ref().and_then(|x| x.proxy.clone()).unwrap_or_default()))
                    set=Callback::new(move |v: String| s.update(|x| if let Some(x) = x { x.proxy = (!v.trim().is_empty()).then_some(v) })) />
            </section>
            <section class="settings-section">
                <h3>{t("Storage")}</h3>
                <NumberField label=t("Delete read entries older than") unit=t("days (0 keeps everything)")
                    get=Signal::derive(move || s.with(|x| x.as_ref().map(|x| x.retention_days.unwrap_or(0).to_string()).unwrap_or_default()))
                    set=Callback::new(move |v: i64| s.update(|x| if let Some(x) = x { x.retention_days = (v > 0).then_some(v) })) />
                <p class="muted small">{t("Starred and read-later entries are always kept.")}</p>
            </section>
            <div class="settings-actions">
                <button class="button" on:click=move |_| section_reset(app, "fetch", move |v| if let Ok(f) = serde_json::from_value(v) { s.set(Some(f)) })>{t("Reset")}</button>
                <button class="button primary" on:click=save>{t("Save")}</button>
            </div>
        </Show>
        <section class="settings-section">
            <h3>{t("All feeds")}</h3>
            <p class="muted">{t("See every feed in a table with posting rates and status, and change many at once.")}</p>
            <button class="button" on:click=move |_| app.modal.set(Modal::FeedManager)>{t("Open the feed manager")}</button>
        </section>
        <section class="settings-section">
            <h3>{t("Feed health")}</h3>
            <Show when=move || broken.with(|b| !b.is_empty()) fallback=|| view! { <p class="muted small">{t("All feeds refreshed fine on their last check.")}</p> }>
                <ul class="health" role="list">
                    <For each=move || broken.get() key=|f| f.id children=move |f| {
                        let id = f.id;
                        view! {
                            <li>
                                <div>
                                    <strong>{f.display_title().to_string()}</strong>
                                    <small class="muted">{match f.error_since {
                                        Some(ts) => tf!("Failing since {time} · {error}", time = relative_time(ts), error = f.last_error.clone().unwrap_or_default()),
                                        None => tf!("Failing · {error}", error = f.last_error.clone().unwrap_or_default()),
                                    }}</small>
                                </div>
                                <button class="button" on:click=move |_| app.refetch(id)>{t("Re-fetch")}</button>
                                <button class="button" on:click=move |_| app.modal.set(Modal::EditFeed(id))>{t("Edit")}</button>
                            </li>
                        }
                    } />
                </ul>
            </Show>
        </section>
    }
}

#[component]
fn NumberField(
    label: String,
    unit: String,
    get: Signal<String>,
    set: Callback<i64>,
) -> impl IntoView {
    view! {
        <label class="setting">
            <span class="setting-text"><span>{label}</span>{(!unit.is_empty()).then(|| view! { <small>{unit}</small> })}</span>
            <input type="number" min="0" prop:value=move || get.get() on:change=move |ev| { if let Ok(v) = event_target_value(&ev).parse() { set.run(v) } } />
        </label>
    }
}

#[component]
fn TextField(
    label: String,
    placeholder: String,
    get: Signal<String>,
    set: Callback<String>,
) -> impl IntoView {
    view! {
        <label class="setting stacked">
            <span class="setting-text"><span>{label}</span></span>
            <input type="text" placeholder=placeholder spellcheck="false" prop:value=move || get.get() on:change=move |ev| set.run(event_target_value(&ev)) />
        </label>
    }
}

#[component]
fn MediaTab() -> impl IntoView {
    let app = app();
    let s: RwSignal<Option<MediaSettings>> = RwSignal::new(None);
    spawn_local(async move {
        if let Ok(v) = api::media_settings().await {
            s.set(Some(v));
        }
    });
    let save = move |v: MediaSettings| {
        spawn_local(async move {
            match api::save_media_settings(&v).await {
                Ok(saved) => {
                    app.proxy_images.set(saved.proxy_images);
                    s.set(Some(saved));
                }
                Err(e) => app.error(e.message),
            }
        });
    };
    let toggle = move |f: fn(&MediaSettings) -> bool, g: fn(&mut MediaSettings, bool)| {
        (
            Signal::derive(move || s.with(|x| x.as_ref().map(f).unwrap_or(false))),
            Callback::new(move |v: bool| {
                if let Some(mut x) = s.get_untracked() {
                    g(&mut x, v);
                    save(x);
                }
            }),
        )
    };
    let (p_g, p_s) = toggle(|x| x.proxy_images, |x, v| x.proxy_images = v);
    let (d_g, d_s) = toggle(|x| x.probe_dimensions, |x, v| x.probe_dimensions = v);
    let (b_g, b_s) = toggle(|x| x.blurhash, |x, v| x.blurhash = v);
    let admin = crate::auth::is_admin();
    view! {
        {(!admin).then(|| view! { <p class="muted small">{t("Image and media settings are server-wide; an admin manages them.")}</p> })}
        <Show when=move || admin && s.with(|x| x.is_some()) fallback=move || view! { {admin.then(|| view! { <p class="muted">{t("Loading…")}</p> })} }>
            <section class="settings-section">
                <h3>{t("Images")}</h3>
                <Toggle label=t("Load images through Lumen") hint=t("Image hosts see Lumen instead of you: no IP address, cookies or referrer. Also fixes hotlink-protected images.") get=p_g set=p_s />
                <NumberField label=t("Image cache") unit=t("MB on disk (0 turns caching off)")
                    get=Signal::derive(move || s.with(|x| x.as_ref().map(|x| x.image_cache_mb.to_string()).unwrap_or_default()))
                    set=Callback::new(move |v: i64| if let Some(mut x) = s.get_untracked() { x.image_cache_mb = v.max(0) as u64; save(x) }) />
                <Toggle label=t("Work out image sizes") hint=t("Keeps layouts from jumping while images load.") get=d_g set=d_s />
                <Toggle label=t("Blurred placeholders") hint=t("A soft preview of each entry's first image.") get=b_g set=b_s />
            </section>
            <div class="settings-actions">
                <button class="button" on:click=move |_| section_reset(app, "media", move |v| if let Ok(m) = serde_json::from_value::<MediaSettings>(v) {
                    app.proxy_images.set(m.proxy_images);
                    s.set(Some(m));
                })>{t("Reset")}</button>
            </div>
        </Show>
    }
}

#[component]
fn ShortcutsTab() -> impl IntoView {
    view! {
        <p class="muted small">{t("Every action is also in the command palette (⌘K).")}</p>
        <crate::shortcuts::ShortcutEditor />
    }
}

/// Shortcuts grouped by category, straight from the command registry.
#[component]
pub fn ShortcutList() -> impl IntoView {
    view! {
        <div class="shortcuts">
            {Category::ALL.into_iter().map(|cat| view! {
                <section>
                    <h3>{t(cat.label())}</h3>
                    <dl>
                        {COMMANDS.iter().filter(|c| c.category == cat && !crate::shortcuts::keys_for(c).is_empty()).map(|c| view! {
                            <div class="shortcut">
                                <dt>{crate::shortcuts::keys_for(c).split(' ').map(|alt| alt.to_string()).collect::<Vec<_>>().into_iter().map(|alt| view! {
                                    <span class="keyset">{alt.split('·').map(|k| view! { <kbd>{k.to_string()}</kbd> }).collect_view()}</span>
                                }).collect_view()}</dt>
                                <dd>{t(c.title)}</dd>
                            </div>
                        }).collect_view()}
                    </dl>
                </section>
            }).collect_view()}
        </div>
    }
}

#[component]
fn DataTab() -> impl IntoView {
    let app = app();
    let busy = RwSignal::new(false);
    let maintenance = move |what: &'static str| {
        busy.set(true);
        spawn_local(async move {
            let r = if what == "vacuum" {
                api::vacuum().await
            } else {
                api::reindex().await
            };
            busy.set(false);
            match r {
                Ok(()) => app.toast(if what == "vacuum" {
                    t("Database compacted")
                } else {
                    t("Search index rebuilt")
                }),
                Err(e) => app.error(e.message),
            }
        });
    };
    view! {
        <DataPanel />
        <section class="settings-section" class:hidden=!crate::auth::is_admin()>
            <h3><Icon i=I::Layers size=16 />{t("Maintenance")}</h3>
            <div class="row-buttons">
                <button class="button" disabled=move || busy.get() on:click=move |_| maintenance("vacuum")>{t("Compact database")}</button>
                <button class="button" disabled=move || busy.get() on:click=move |_| maintenance("reindex")>{t("Rebuild search index")}</button>
                <button class="button" disabled=move || busy.get() on:click=move |_| {
                    busy.set(true);
                    spawn_local(async move {
                        let r = api::clear_cache().await;
                        busy.set(false);
                        match r {
                            Ok(v) => app.toast(tf!("Image cache emptied ({size} MB freed)", size = v["bytes"].as_u64().unwrap_or(0) / 1_048_576)),
                            Err(e) => app.error(e.message),
                        }
                    });
                }>{t("Empty the image cache")}</button>
            </div>
        </section>
        <section class="settings-section" class:hidden=!crate::auth::is_admin()>
            <h3>{t("Backup")}</h3>
            <p class="muted small">{t("A copy of the whole database, every account included. Keep it together with secret.key from the server's data folder: saved tokens and passwords for integrations need both. To restore, stop Lumen and put the file in place of lumen.db.")}</p>
            <a class="button" href="/api/admin/backup" download>{t("Download a backup")}</a>
        </section>
        <section class="settings-section">
            <h3>{t("This device")}</h3>
            <p class="muted small">{t("Forget what this browser remembers (theme, pane sizes, custom shortcuts, cached app files) and reload. Your library and settings on the server stay.")}</p>
            <button class="button" on:click=move |_| {
                if window().confirm_with_message(&t("Reset Lumen on this device and reload?")).unwrap_or(false) {
                    crate::util::reset_device();
                }
            }>{t("Reset this device")}</button>
        </section>
    }
}
