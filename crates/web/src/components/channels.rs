//! Settings › Notifications: browser permission and push for this device,
//! external channels (ntfy, Gotify, Telegram, webhook), recent notifications.

use leptos::{prelude::*, task::spawn_local};
use lumen_types::*;

use crate::tf;
use crate::{
    api,
    i18n::t,
    icons::{I, Icon},
    notifications::{self, device_name, push_supported},
    state::{Modal, app},
    util::{load_pref, relative_time, save_pref},
};

const PUSH_PREF: &str = "push_channel_id";

#[component]
pub fn NotificationsTab() -> impl IntoView {
    let app = app();
    let channels = RwSignal::new(Vec::<Channel>::new());
    let recent = RwSignal::new(Vec::<Notification>::new());
    let perm = RwSignal::new(notifications::permission());
    let editing = RwSignal::new(None::<Option<Channel>>); // Some(None) = new
    let busy = RwSignal::new(false);
    let this_device = RwSignal::new(load_pref(PUSH_PREF).and_then(|v| v.parse::<i64>().ok()));
    let reload = move || {
        spawn_local(async move {
            if let Ok(c) = api::channels().await {
                channels.set(c);
            }
            if let Ok(n) = api::notifications_list().await {
                recent.set(n);
            }
        });
    };
    reload();

    let push_on = move || {
        this_device
            .get()
            .is_some_and(|id| channels.with(|c| c.iter().any(|x| x.id == id && x.enabled)))
    };
    let enable_push = move |_| {
        busy.set(true);
        spawn_local(async move {
            let result = async {
                let key = api::vapid_key().await.map_err(|e| e.message)?;
                let key = key
                    .get("public_key")
                    .and_then(|k| k.as_str())
                    .unwrap_or_default()
                    .to_string();
                let sub = notifications::subscribe_push(&key).await?;
                // Replace this device's old channel, if any.
                if let Some(old) = this_device.get_untracked() {
                    let _ = api::delete_channel(old).await;
                }
                api::create_channel(&ChannelInput {
                    kind: ChannelKind::WebPush,
                    name: device_name(),
                    enabled: true,
                    config: ChannelConfig::default(),
                    secret: Some(sub),
                })
                .await
                .map_err(|e| e.message)
            }
            .await;
            busy.set(false);
            perm.set(notifications::permission());
            match result {
                Ok(c) => {
                    save_pref(PUSH_PREF, &c.id.to_string());
                    this_device.set(Some(c.id));
                    app.toast(t("Push notifications are on for this browser"));
                    reload();
                }
                Err(e) => app.error(tf!("Couldn't turn on push: {error}", error = e)),
            }
        });
    };
    let disable_push = move |_| {
        let Some(id) = this_device.get_untracked() else {
            return;
        };
        spawn_local(async move {
            notifications::unsubscribe_push().await;
            let _ = api::delete_channel(id).await;
            save_pref(PUSH_PREF, "");
            this_device.set(None);
            reload();
        });
    };

    view! {
        <section class="settings-section">
            <h3>{t("How notifications work")}</h3>
            <p class="muted">{t("Lumen notifies you when a rule with “Notify me” matches a new entry. Every notification shows in the app; the channels below also receive it.")}</p>
            <button class="button" on:click=move |_| app.modal.set(Modal::Rules)><Icon i=I::Bolt size=15 />{t("Open rules")}</button>
        </section>
        <section class="settings-section">
            <h3>{t("This browser")}</h3>
            <div class="setting">
                <span class="setting-text"><span>{t("System notifications while Lumen is open in the background")}</span>
                    <small>{move || match perm.get().as_str() {
                        "granted" => t("Allowed."),
                        "denied" => t("Blocked in the browser's site settings."),
                        "unsupported" => t("Not supported by this browser."),
                        _ => t("Not asked yet."),
                    }}</small></span>
                <Show when=move || perm.get() == "default">
                    <button class="button" on:click=move |_| notifications::request_permission(move |p| perm.set(p))>{t("Allow")}</button>
                </Show>
            </div>
            <div class="setting">
                <span class="setting-text"><span>{t("Push notifications, even when Lumen is closed")}</span>
                    <small>{move || if !push_supported() {
                        t("This browser doesn't support Web Push (on iPhone, add Lumen to the Home Screen first).")
                    } else if push_on() {
                        tf!("On for {device}.", device = device_name())
                    } else {
                        t("Delivered by your browser's push service; Lumen must be reachable over HTTPS (or localhost).")
                    }}</small></span>
                {move || if push_on() {
                    view! { <button class="button" on:click=disable_push>{t("Turn off")}</button> }.into_any()
                } else {
                    view! { <button class="button primary" disabled=move || busy.get() || !push_supported() on:click=enable_push>{t("Turn on")}</button> }.into_any()
                }}
            </div>
        </section>
        <section class="settings-section">
            <h3>{t("Channels")}
                <button class="link" on:click=move |_| editing.set(Some(None))>{t("+ Add")}</button></h3>
            <ul class="channel-list" role="list">
                {move || channels.get().into_iter().map(|c| {
                    let id = c.id;
                    let c2 = c.clone();
                    let mine = this_device.get() == Some(id);
                    let toggle_c = c.clone();
                    view! {
                        <li class="channel">
                            <input type="checkbox" class="switch" role="switch" aria-label=tf!("Enable {name}", name = c.name) prop:checked=c.enabled
                                on:change=move |ev| {
                                    let on = event_target_checked(&ev);
                                    let c = toggle_c.clone();
                                    spawn_local(async move {
                                        let input = ChannelInput { kind: c.kind, name: c.name.clone(), enabled: on, config: c.config.clone(), secret: None };
                                        match api::update_channel(c.id, &input).await { Ok(_) => reload(), Err(e) => app.error(e.message) }
                                    });
                                } />
                            <div class="channel-text">
                                <span>{c.name.clone()}{mine.then(|| view! { <span class="badge">{t("this browser")}</span> })}</span>
                                <small>{t(c.kind.label())}
                                    {c.last_error.clone().map(|e| view! { " · " <span class="error">{e}</span> })}
                                    {(c.last_error.is_none()).then(|| c.last_sent_at.map(|ts| format!(" · {}", tf!("last sent {time}", time = relative_time(ts)))))}
                                </small>
                            </div>
                            <button class="button" disabled=move || busy.get() on:click=move |_| {
                                busy.set(true);
                                spawn_local(async move {
                                    match api::test_channel(id).await {
                                        Ok(()) => app.toast(t("Test sent")),
                                        Err(e) => app.error(tf!("Test failed: {error}", error = e.message)),
                                    }
                                    busy.set(false);
                                    reload();
                                });
                            }>{t("Send test")}</button>
                            {(c.kind != ChannelKind::WebPush).then(|| view! {
                                <button class="icon-btn small" title=t("Edit") aria-label=t("Edit channel") on:click=move |_| editing.set(Some(Some(c2.clone())))><Icon i=I::Edit size=15 /></button>
                            })}
                            <button class="icon-btn small" title=t("Delete") aria-label=t("Delete channel") on:click=move |_| {
                                spawn_local(async move {
                                    let _ = api::delete_channel(id).await;
                                    if this_device.get_untracked() == Some(id) { save_pref(PUSH_PREF, ""); this_device.set(None); }
                                    reload();
                                });
                            }><Icon i=I::Trash size=15 /></button>
                        </li>
                    }
                }).collect_view()}
            </ul>
            <Show when=move || channels.with(|c| c.is_empty())>
                <p class="muted">{t("No channels yet. Add ntfy, Gotify or Telegram to get notifications on your phone.")}</p>
            </Show>
            {move || editing.get().map(|c| view! { <ChannelForm existing=c on_done=Callback::new(move |_| { editing.set(None); reload(); }) /> })}
        </section>
        <section class="settings-section">
            <h3>{t("Recent")}</h3>
            <ul class="recent-notifications" role="list">
                {move || recent.get().into_iter().map(|n| {
                    let eid = n.entry_id;
                    view! {
                        <li><button class="link" on:click=move |_| if let Some(id) = eid { app.modal.set(Modal::None); app.ensure_cached(id); app.activate_entry(id); }>{n.title.clone()}</button>
                            <small class="muted">{relative_time(n.created_at)}</small></li>
                    }
                }).collect_view()}
            </ul>
            <Show when=move || recent.with(|r| r.is_empty())><p class="muted">{t("Nothing yet.")}</p></Show>
        </section>
    }
}

#[component]
fn ChannelForm(existing: Option<Channel>, on_done: Callback<()>) -> impl IntoView {
    let app = app();
    let id = existing.as_ref().map(|c| c.id);
    let has_secret = existing.as_ref().is_some_and(|c| c.has_secret);
    let kind = RwSignal::new(
        existing
            .as_ref()
            .map(|c| c.kind)
            .unwrap_or(ChannelKind::Ntfy),
    );
    let name = RwSignal::new(
        existing
            .as_ref()
            .map(|c| c.name.clone())
            .unwrap_or_default(),
    );
    let cfg = RwSignal::new(
        existing
            .as_ref()
            .map(|c| c.config.clone())
            .unwrap_or_default(),
    );
    let secret = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let field = move |label: String,
                      placeholder: String,
                      get: fn(&ChannelConfig) -> Option<String>,
                      set: fn(&mut ChannelConfig, Option<String>)| {
        view! {
            <label>{label}<input type="text" placeholder=placeholder prop:value=move || cfg.with(|c| get(c).unwrap_or_default())
                on:input=move |ev| { let v = event_target_value(&ev); cfg.update(|c| set(c, (!v.trim().is_empty()).then(|| v.trim().to_string()))); } /></label>
        }
    };
    let save = move |_| {
        let input = ChannelInput {
            kind: kind.get_untracked(),
            name: name.get_untracked(),
            enabled: true,
            config: cfg.get_untracked(),
            secret: {
                let s = secret.get_untracked();
                if s.is_empty() && id.is_some() {
                    None
                } else {
                    Some(s)
                }
            },
        };
        spawn_local(async move {
            let r = match id {
                Some(id) => api::update_channel(id, &input).await,
                None => api::create_channel(&input).await,
            };
            match r {
                Ok(_) => {
                    app.toast(t("Channel saved"));
                    on_done.run(());
                }
                Err(e) => error.set(Some(e.message)),
            }
        });
    };
    view! {
        <div class="channel-form">
            <div class="form-grid">
                <label>{t("Type")}<select disabled=id.is_some() on:change=move |ev| {
                    let k = ChannelKind::ALL.into_iter().find(|k| k.as_str() == event_target_value(&ev)).unwrap_or(ChannelKind::Ntfy);
                    kind.set(k);
                    if name.get_untracked().is_empty() { name.set(k.label().to_string()); }
                }>
                    {ChannelKind::ALL.into_iter().filter(|k| *k != ChannelKind::WebPush).map(|k| view! { <option value=k.as_str() selected=move || kind.get() == k>{t(k.label())}</option> }).collect_view()}
                </select></label>
                <label>{t("Name")}<input type="text" placeholder=t("My phone") prop:value=move || name.get() on:input=move |ev| name.set(event_target_value(&ev)) /></label>
                {move || match kind.get() {
                    ChannelKind::Ntfy => view! {
                        {field(t("Server"), "https://ntfy.sh".into(), |c| c.url.clone(), |c, v| c.url = v)}
                        {field(t("Topic"), t("lumen-a1b2c3 (pick something hard to guess)"), |c| c.topic.clone(), |c, v| c.topic = v)}
                    }.into_any(),
                    ChannelKind::Gotify => field(t("Server"), "https://gotify.example.com".into(), |c| c.url.clone(), |c, v| c.url = v).into_any(),
                    ChannelKind::Telegram => view! {
                        {field(t("Chat id"), "123456789".into(), |c| c.chat_id.clone(), |c, v| c.chat_id = v)}
                        {field(t("API server (optional)"), "https://api.telegram.org".into(), |c| c.url.clone(), |c, v| c.url = v)}
                    }.into_any(),
                    ChannelKind::Webhook | ChannelKind::WebPush => field(t("URL"), "https://example.com/hook".into(), |c| c.url.clone(), |c, v| c.url = v).into_any(),
                    ChannelKind::Email => view! {
                        {field(t("SMTP server"), "smtp.example.com".into(), |c| c.smtp_host.clone(), |c, v| c.smtp_host = v)}
                        {field(t("Port (465 TLS, 587 STARTTLS)"), "587".into(), |c| c.smtp_port.map(|p| p.to_string()), |c, v| c.smtp_port = v.and_then(|p| p.parse().ok()))}
                        {field(t("User name"), "you@example.com".into(), |c| c.username.clone(), |c, v| c.username = v)}
                        {field(t("From"), "lumen@example.com".into(), |c| c.from.clone(), |c, v| c.from = v)}
                        {field(t("To"), "you@example.com".into(), |c| c.to.clone(), |c, v| c.to = v)}
                    }.into_any(),
                }}
                {move || kind.get().secret_label().map(|label| view! {
                    <label>{t(label)}<input type="password" autocomplete="off"
                        placeholder=if has_secret { t("unchanged (type to replace)") } else { String::new() }
                        prop:value=move || secret.get() on:input=move |ev| secret.set(event_target_value(&ev)) /></label>
                })}
            </div>
            <p class="muted small-print">{t("Tokens are encrypted on the server and never shown again.")}</p>
            {move || error.get().map(|e| view! { <p class="error" role="alert">{e}</p> })}
            <div class="form-actions">
                <button class="button" on:click=move |_| on_done.run(())>{t("Cancel")}</button>
                <button class="button primary" on:click=save>{t("Save channel")}</button>
            </div>
        </div>
    }
}
