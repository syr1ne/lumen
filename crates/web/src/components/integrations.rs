//! Integrations: the "Save to…" menu, and Settings › Integrations (built-in
//! catalogue, custom integrations, export/import).

use std::collections::BTreeMap;

use leptos::{prelude::*, task::spawn_local};
use lumen_types::*;
use wasm_bindgen::JsCast;

use crate::{
    api,
    icons::{I, Icon},
    state::{App, app},
    util::open_in_new_tab,
};

/// Built-in states and custom integrations, shared by menus and settings.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Integrations {
    pub states: Vec<IntegrationState>,
    pub custom: Vec<CustomIntegration>,
}

pub fn reload(app: App) {
    spawn_local(async move {
        if let (Ok(states), Ok(custom)) =
            (api::integrations().await, api::custom_integrations().await)
        {
            app.integrations.set(Integrations { states, custom });
        }
    });
}

/// Text currently selected on the page (for memos and `[selection]`).
fn selection() -> Option<String> {
    window()
        .get_selection()
        .ok()
        .flatten()
        .and_then(|s| s.to_string().as_string())
        .filter(|s| !s.trim().is_empty())
}

fn open_target(url: &str) {
    if url.starts_with("http://") || url.starts_with("https://") {
        open_in_new_tab(url);
    } else {
        // App URL schemes open best from the current tab.
        let _ = window().location().set_href(url);
    }
}

fn handle(app: App, r: Result<SaveResult, api::ApiError>, label: &str) {
    match r {
        Ok(r) => {
            if let Some(u) = &r.open_url {
                open_target(u);
            }
            match r.view_url {
                Some(u) => app.toast_action(r.message, "View", move || open_in_new_tab(&u)),
                None => app.toast(r.message),
            }
        }
        Err(e) => app.error(format!("{label}: {}", e.message)),
    }
}

pub fn save_builtin(app: App, entry_id: i64, kind: &'static str) {
    let label = integration_spec(kind).map(|s| s.label).unwrap_or(kind);
    let sel = selection();
    app.toast(format!("Saving to {label}…"));
    spawn_local(async move {
        let r = api::save_entry(entry_id, kind, &SaveRequest { selection: sel }).await;
        handle(app, r, &format!("Couldn't save to {label}"));
    });
}

pub fn run_custom(app: App, entry_id: i64, c: CustomIntegration) {
    let sel = selection();
    spawn_local(async move {
        let r = api::run_custom(entry_id, c.id, &SaveRequest { selection: sel }).await;
        handle(app, r, &c.name);
    });
}

/// Enabled integrations as (label, action) pairs, for menus and the palette.
/// A menu entry: label and what to do with an entry id.
pub type Target = (String, std::sync::Arc<dyn Fn(i64) + Send + Sync>);

pub fn targets(app: App) -> Vec<Target> {
    let mut out: Vec<Target> = vec![];
    app.integrations.with_untracked(|i| {
        for st in i.states.iter().filter(|s| s.enabled && s.configured) {
            if let Some(spec) = integration_spec(&st.kind) {
                let kind = spec.kind;
                out.push((
                    spec.label.to_string(),
                    std::sync::Arc::new(move |id| save_builtin(app, id, kind)),
                ));
            }
        }
        for c in i.custom.iter().filter(|c| c.enabled) {
            let c2 = c.clone();
            out.push((
                c.name.clone(),
                std::sync::Arc::new(move |id| run_custom(app, id, c2.clone())),
            ));
        }
    });
    out
}

/// The "Save to…" menu for the open entry.
#[component]
pub fn SaveMenu() -> impl IntoView {
    let app = app();
    view! {
        {move || app.save_menu.get().map(|(entry_id, x, y)| {
            let close = move || app.save_menu.set(None);
            let items = targets(app);
            let (vw, vh) = crate::util::viewport();
            let h = 60.0 + 34.0 * items.len() as f64;
            view! {
                <div class="menu-backdrop" on:click=move |_| close() on:contextmenu=move |ev| { ev.prevent_default(); close(); }></div>
                <div class="menu" role="menu" style:left=format!("{}px", x.min(vw - 250.0).max(8.0)) style:top=format!("{}px", y.min(vh - h).max(8.0))>
                    <div class="menu-title">"Save to"</div>
                    {if items.is_empty() {
                        view! { <p class="menu-empty">"No integrations turned on yet."</p> }.into_any()
                    } else {
                        items.into_iter().map(|(label, run)| view! {
                            <button class="menu-item" role="menuitem" on:click=move |_| { close(); run(entry_id); }>
                                <Icon i=I::Upload size=16 /><span class="menu-label">{label}</span>
                            </button>
                        }).collect_view().into_any()
                    }}
                    <div class="menu-sep"></div>
                    <button class="menu-item" role="menuitem" on:click=move |_| { close(); app.modal.set(crate::state::Modal::Settings(crate::state::SettingsTab::Integrations)); }>
                        <Icon i=I::Edit size=16 /><span class="menu-label">"Set up integrations…"</span>
                    </button>
                </div>
            }
        })}
    }
}

// ── Settings › Integrations ─────────────────────────────────────────────────

#[component]
pub fn IntegrationsTab() -> impl IntoView {
    let app = app();
    reload(app);
    let query = RwSignal::new(String::new());
    let open = RwSignal::new(None::<&'static str>);
    let import_file = move |ev: web_sys::Event| {
        let Some(input) = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::HtmlInputElement>().ok())
        else {
            return;
        };
        let Some(file) = input.files().and_then(|f| f.get(0)) else {
            return;
        };
        input.set_value("");
        spawn_local(async move {
            let text = wasm_bindgen_futures::JsFuture::from(file.text())
                .await
                .ok()
                .and_then(|v| v.as_string())
                .unwrap_or_default();
            match serde_json::from_str::<IntegrationsExport>(&text) {
                Ok(x) => match api::import_integrations(&x).await {
                    Ok(_) => {
                        app.toast("Integrations imported");
                        reload(app);
                    }
                    Err(e) => app.error(format!("Import failed: {}", e.message)),
                },
                Err(e) => app.error(format!("That isn't a Lumen integrations file: {e}")),
            }
        });
    };
    view! {
        <section class="settings-section">
            <input class="filter" type="search" placeholder="Search integrations" aria-label="Search integrations"
                prop:value=move || query.get() on:input=move |ev| query.set(event_target_value(&ev)) />
        </section>
        {[READ_LATER, NOTES, MEDIA].into_iter().map(|cat| view! {
            <section class="settings-section" class:hidden=move || {
                let q = query.get().to_lowercase();
                !INTEGRATIONS.iter().any(|s| s.category == cat && (q.is_empty() || s.label.to_lowercase().contains(&q)))
            }>
                <h3>{cat}</h3>
                {INTEGRATIONS.iter().filter(|s| s.category == cat).map(|spec| {
                    let kind = spec.kind;
                    let label = spec.label.to_lowercase();
                    let state = move || app.integrations.with(|i| i.states.iter().find(|s| s.kind == kind).cloned());
                    view! {
                        <div class="integration" class:hidden=move || { let q = query.get().to_lowercase(); !q.is_empty() && !label.contains(&q) }>
                            <button class="integration-head" aria-expanded=move || (open.get() == Some(kind)).to_string()
                                on:click=move |_| open.update(|o| *o = if *o == Some(kind) { None } else { Some(kind) })>
                                <span class="integration-name">{spec.label}</span>
                                {move || {
                                    let (cls, text) = match state() {
                                        Some(s) if s.enabled && s.configured => ("chip on", "On"),
                                        Some(s) if s.configured => ("chip", "Off"),
                                        Some(s) if !s.config.is_empty() || !s.secrets_set.is_empty() => ("chip warn", "Needs setup"),
                                        _ => ("chip", "Not set up"),
                                    };
                                    view! { <span class=cls>{text}</span> }
                                }}
                                <span class="chevron" class:open=move || open.get() == Some(kind)><Icon i=I::Chevron size=12 /></span>
                            </button>
                            <Show when=move || open.get() == Some(kind)>
                                {move || state().map(|st| view! { <IntegrationForm spec=spec state=st /> })}
                            </Show>
                        </div>
                    }
                }).collect_view()}
            </section>
        }).collect_view()}
        <CustomIntegrations />
        <section class="settings-section">
            <h3>"Backup"</h3>
            <div class="row-buttons">
                <a class="button" href="/api/integrations/export" download="lumen-integrations.json">"Export (without secrets)"</a>
                <a class="button" href="/api/integrations/export?secrets=true" download="lumen-integrations-with-secrets.json"
                    title="The file contains your tokens and passwords in plain text">"Export with secrets"</a>
                <label class="button">"Import…"<input type="file" accept=".json,application/json" class="visually-hidden" on:change=import_file /></label>
            </div>
        </section>
    }
}

#[component]
fn IntegrationForm(spec: &'static IntegrationSpec, state: IntegrationState) -> impl IntoView {
    let app = app();
    let enabled = RwSignal::new(state.enabled);
    let config = RwSignal::new(state.config.clone());
    let secrets = RwSignal::new(BTreeMap::<String, String>::new());
    let error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let databases = RwSignal::new(Vec::<(String, String)>::new());
    let props = RwSignal::new(Vec::<(String, String)>::new());
    let get = move |k: &str| {
        config.with(|c| {
            c.get(k)
                .and_then(|v| v.as_str().map(String::from))
                .unwrap_or_default()
        })
    };
    let save = move |_| {
        busy.set(true);
        error.set(None);
        let input = IntegrationInput {
            enabled: enabled.get_untracked(),
            config: config.get_untracked(),
            secrets: secrets.get_untracked(),
        };
        spawn_local(async move {
            busy.set(false);
            match api::save_integration(spec.kind, &input).await {
                Ok(_) => {
                    app.toast(format!("{} saved", spec.label));
                    secrets.set(BTreeMap::new());
                    reload(app);
                }
                Err(e) => error.set(Some(e.message)),
            }
        });
    };
    let load_databases = move |_| {
        let token = secrets.with_untracked(|s| s.get("token").cloned());
        spawn_local(async move {
            match api::notion_databases(token).await {
                Ok(d) => {
                    if d.is_empty() {
                        app.toast("No databases found: share one with your integration in Notion (… › Connections)");
                    }
                    databases.set(d);
                }
                Err(e) => app.error(e.message),
            }
        });
    };
    let load_props = move |_| {
        let db = get("database_id");
        spawn_local(async move {
            match api::notion_properties(&db).await {
                Ok(p) => props.set(p),
                Err(e) => app.error(format!(
                    "Save the database first, then load its fields: {}",
                    e.message
                )),
            }
        });
    };
    view! {
        <div class="integration-body">
            <p class="muted">{spec.description}</p>
            <label class="setting">
                <span class="setting-text"><span>"Turned on"</span><small>"Shows in the “Save to…” menu and the command palette."</small></span>
                <input type="checkbox" class="switch" role="switch" prop:checked=move || enabled.get() on:change=move |ev| enabled.set(event_target_checked(&ev)) />
            </label>
            <div class="form-grid">
                {spec.fields.iter().map(|f| {
                    let key = f.key;
                    match f.kind {
                        InputKind::Secret => {
                            let set = state.secrets_set.iter().any(|s| s == key);
                            view! {
                                <label>{f.label}{f.required.then_some(" *")}
                                    <input type="password" autocomplete="off" placeholder=if set { "saved (type to replace)" } else { f.placeholder }
                                        prop:value=move || secrets.with(|s| s.get(key).cloned().unwrap_or_default())
                                        on:input=move |ev| { let v = event_target_value(&ev); secrets.update(|s| { s.insert(key.into(), v); }); } />
                                </label>
                            }.into_any()
                        }
                        InputKind::Bool => view! {
                            <label class="op"><input type="checkbox" prop:checked=move || config.with(|c| c.get(key).and_then(|v| v.as_bool()).unwrap_or(false))
                                on:change=move |ev| { let v = event_target_checked(&ev); config.update(|c| { c.insert(key.into(), serde_json::Value::Bool(v)); }); } />{f.label}</label>
                        }.into_any(),
                        _ if spec.kind == "notion" && key == "database_id" => view! {
                            <label>{f.label}" *"
                                <div class="inline-pick">
                                    <select on:change=move |ev| { let v = event_target_value(&ev); config.update(|c| { c.insert(key.into(), v.into()); }); }>
                                        <option value="">{move || if get(key).is_empty() { "Load your databases →".to_string() } else { format!("Current: {}", get(key)) }}</option>
                                        {move || databases.get().into_iter().map(|(id, name)| { let sel = get(key) == id; view! { <option value=id selected=sel>{name}</option> } }).collect_view()}
                                    </select>
                                    <button class="button" on:click=load_databases>"Load"</button>
                                </div>
                            </label>
                        }.into_any(),
                        _ if spec.kind == "notion" && (key == "title_property" || key == "url_property") => view! {
                            <label>{f.label}
                                <div class="inline-pick">
                                    <input type="text" placeholder=f.placeholder prop:value=move || get(key)
                                        on:input=move |ev| { let v = event_target_value(&ev); config.update(|c| { c.insert(key.into(), v.into()); }); } />
                                    {(key == "title_property").then(|| view! { <button class="button" on:click=load_props>"Fields"</button> })}
                                </div>
                                {move || (!props.with(|p| p.is_empty())).then(|| {
                                    let want = if key == "title_property" { "title" } else { "url" };
                                    let names: Vec<String> = props.with(|p| p.iter().filter(|(_, t)| t == want).map(|(n, _)| n.clone()).collect());
                                    view! { <small class="muted">{format!("Matching fields: {}", if names.is_empty() { "none".into() } else { names.join(", ") })}</small> }
                                })}
                            </label>
                        }.into_any(),
                        _ => view! {
                            <label>{f.label}{f.required.then_some(" *")}
                                <input type=if f.kind == InputKind::Url { "url" } else { "text" } placeholder=f.placeholder prop:value=move || get(key)
                                    on:input=move |ev| { let v = event_target_value(&ev); config.update(|c| { c.insert(key.into(), v.into()); }); } />
                            </label>
                        }.into_any(),
                    }
                }).collect_view()}
            </div>
            {move || error.get().map(|e| view! { <p class="error" role="alert">{e}</p> })}
            <div class="form-actions">
                <button class="button primary" disabled=move || busy.get() on:click=save>"Save"</button>
            </div>
        </div>
    }
}

const ICONS: &[(&str, &str)] = &[
    ("upload", "Send"),
    ("bookmark", "Bookmark"),
    ("article", "Document"),
    ("download", "Download"),
    ("external", "External link"),
    ("link", "Link"),
    ("picture", "Picture"),
    ("star", "Star"),
];

#[component]
fn CustomIntegrations() -> impl IntoView {
    let app = app();
    let editing = RwSignal::new(None::<Option<CustomIntegration>>);
    view! {
        <section class="settings-section">
            <h3>"Custom integrations" <button class="link" on:click=move |_| editing.set(Some(None))>"+ Add"</button></h3>
            <p class="muted">"Send entries to any service with an HTTP request, or open an app with a URL scheme (obsidian://, things://, bear://…)."</p>
            <ul class="channel-list" role="list">
                {move || app.integrations.with(|i| i.custom.clone()).into_iter().map(|c| {
                    let (c2, c3) = (c.clone(), c.clone());
                    view! {
                        <li class="channel">
                            <input type="checkbox" class="switch" role="switch" aria-label=format!("Enable {}", c.name) prop:checked=c.enabled
                                on:change=move |ev| {
                                    let on = event_target_checked(&ev);
                                    let c = c3.clone();
                                    spawn_local(async move {
                                        let input = CustomIntegrationInput { name: c.name, icon: c.icon, kind: c.kind, template: c.template, enabled: on };
                                        match api::update_custom(c.id, &input).await { Ok(_) => reload(app), Err(e) => app.error(e.message) }
                                    });
                                } />
                            <div class="channel-text"><span>{c.name.clone()}</span>
                                <small>{match c.kind { CustomKind::Http => format!("{} {}", if c.template.method.is_empty() { "POST" } else { &c.template.method }, c.template.url), CustomKind::UrlScheme => c.template.url.clone() }}</small></div>
                            <button class="icon-btn small" title="Edit" aria-label="Edit integration" on:click=move |_| editing.set(Some(Some(c2.clone())))><Icon i=I::Edit size=15 /></button>
                            <button class="icon-btn small" title="Delete" aria-label="Delete integration" on:click=move |_| {
                                let id = c.id;
                                spawn_local(async move { let _ = api::delete_custom(id).await; reload(app); });
                            }><Icon i=I::Trash size=15 /></button>
                        </li>
                    }
                }).collect_view()}
            </ul>
            {move || editing.get().map(|c| view! { <CustomForm existing=c on_done=Callback::new(move |_| { editing.set(None); reload(app); }) /> })}
        </section>
    }
}

#[component]
fn CustomForm(existing: Option<CustomIntegration>, on_done: Callback<()>) -> impl IntoView {
    let app = app();
    let id = existing.as_ref().map(|c| c.id);
    let name = RwSignal::new(
        existing
            .as_ref()
            .map(|c| c.name.clone())
            .unwrap_or_default(),
    );
    let icon = RwSignal::new(
        existing
            .as_ref()
            .and_then(|c| c.icon.clone())
            .unwrap_or_else(|| "upload".into()),
    );
    let kind = RwSignal::new(existing.as_ref().map(|c| c.kind).unwrap_or_default());
    let t = RwSignal::new(existing.as_ref().map(|c| c.template.clone()).unwrap_or(
        CustomTemplate {
            method: "POST".into(),
            url: String::new(),
            headers: vec![("Content-Type".into(), "application/json".into())],
            body: "{\n  \"title\": \"[title]\",\n  \"url\": \"[url]\"\n}".into(),
        },
    ));
    let preview = RwSignal::new(None::<Result<RenderedRequest, String>>);
    let error = RwSignal::new(None::<String>);
    let regen = RwSignal::new(0u32);
    let input = move || CustomIntegrationInput {
        name: name.get_untracked(),
        icon: Some(icon.get_untracked()),
        kind: kind.get_untracked(),
        template: t.get_untracked(),
        enabled: true,
    };
    let do_preview = move |_| {
        let Some(entry_id) = app
            .selected
            .get_untracked()
            .or_else(|| app.entries.with_untracked(|l| l.first().map(|e| e.id)))
        else {
            preview.set(Some(Err(
                "Open an entry first to preview against it.".into()
            )));
            return;
        };
        let i = input();
        spawn_local(async move {
            preview.set(Some(
                api::preview_custom(&i, entry_id)
                    .await
                    .map_err(|e| e.message),
            ));
        });
    };
    let save = move |_| {
        let i = input();
        spawn_local(async move {
            let r = match id {
                Some(id) => api::update_custom(id, &i).await,
                None => api::create_custom(&i).await,
            };
            match r {
                Ok(_) => {
                    app.toast("Integration saved");
                    on_done.run(());
                }
                Err(e) => error.set(Some(e.message)),
            }
        });
    };
    view! {
        <div class="channel-form custom-form">
            <div class="form-grid">
                <label>"Name"<input type="text" placeholder="Save to my wiki" prop:value=move || name.get() on:input=move |ev| name.set(event_target_value(&ev)) /></label>
                <label>"Type"<select on:change=move |ev| kind.set(if event_target_value(&ev) == "url_scheme" { CustomKind::UrlScheme } else { CustomKind::Http })>
                    <option value="http" selected=move || kind.get() == CustomKind::Http>"HTTP request (sent by the server)"</option>
                    <option value="url_scheme" selected=move || kind.get() == CustomKind::UrlScheme>"URL scheme (opened on this device)"</option>
                </select></label>
                <label>"Icon"<select on:change=move |ev| icon.set(event_target_value(&ev))>
                    {ICONS.iter().map(|(k, l)| view! { <option value=*k selected=move || icon.get() == *k>{*l}</option> }).collect_view()}
                </select></label>
                <Show when=move || kind.get() == CustomKind::Http>
                    <label>"Method"<select on:change=move |ev| { let v = event_target_value(&ev); t.update(|t| t.method = v); }>
                        {["POST", "PUT", "PATCH", "GET", "DELETE"].into_iter().map(|m| view! { <option value=m selected=move || t.with(|t| t.method.eq_ignore_ascii_case(m))>{m}</option> }).collect_view()}
                    </select></label>
                </Show>
            </div>
            <label class="stacked-field">{move || if kind.get() == CustomKind::Http { "URL" } else { "URL scheme" }}
                <input type="text" placeholder=move || if kind.get() == CustomKind::Http { "https://example.com/api/save?url=[url]" } else { "things:///add?title=[title]&notes=[url]" }
                    prop:value=move || t.with(|t| t.url.clone()) on:input=move |ev| { let v = event_target_value(&ev); t.update(|t| t.url = v); } /></label>
            <Show when=move || kind.get() == CustomKind::Http>
                <div class="stacked-field">"Headers"
                    {move || { regen.get(); t.with_untracked(|t| t.headers.clone()).into_iter().enumerate().map(|(i, (k, v))| view! {
                        <div class="cond rewrite">
                            <input type="text" placeholder="Header" prop:value=k on:input=move |ev| { let x = event_target_value(&ev); t.update(|t| if let Some(h) = t.headers.get_mut(i) { h.0 = x; }); } />
                            <input type="text" placeholder="Value ([placeholders] allowed)" prop:value=v on:input=move |ev| { let x = event_target_value(&ev); t.update(|t| if let Some(h) = t.headers.get_mut(i) { h.1 = x; }); } />
                            <button class="icon-btn small" aria-label="Remove header" on:click=move |_| { t.update(|t| { if i < t.headers.len() { t.headers.remove(i); } }); regen.update(|g| *g += 1); }><Icon i=I::X size=14 /></button>
                        </div>
                    }).collect_view() }}
                    <button class="link" on:click=move |_| { t.update(|t| t.headers.push((String::new(), String::new()))); regen.update(|g| *g += 1); }>"+ Header"</button>
                </div>
                <label class="stacked-field">"Body"
                    <textarea rows="5" prop:value=move || t.with(|t| t.body.clone()) on:input=move |ev| { let v = event_target_value(&ev); t.update(|t| t.body = v); }></textarea></label>
            </Show>
            <details class="guides"><summary>"Placeholders"</summary>
                <dl>{PLACEHOLDERS.iter().map(|(k, d)| view! { <dt><code>{*k}</code></dt><dd>{*d}</dd> }).collect_view()}</dl>
                <p class="muted">"In URLs, values are URL-encoded; in JSON bodies they're escaped for JSON strings."</p>
            </details>
            {move || preview.get().map(|p| match p {
                Ok(r) => view! { <pre class="example">{format!("{} {}\n{}\n\n{}", r.method, r.url, r.headers.iter().map(|(k, v)| format!("{k}: {v}")).collect::<Vec<_>>().join("\n"), r.body)}</pre> }.into_any(),
                Err(e) => view! { <p class="error">{e}</p> }.into_any(),
            })}
            {move || error.get().map(|e| view! { <p class="error" role="alert">{e}</p> })}
            <div class="form-actions">
                <button class="button" on:click=move |_| on_done.run(())>"Cancel"</button>
                <button class="button" on:click=do_preview>"Preview with the open entry"</button>
                <button class="button primary" on:click=save>"Save"</button>
            </div>
        </div>
    }
}
