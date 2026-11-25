//! Settings › AI: providers (your own keys or a local model), the model for
//! each task, reading and chat behaviour, shortcuts and token use.

use leptos::{prelude::*, task::spawn_local};
use lumen_types::*;

use crate::{
    ai::LANGUAGES,
    api,
    icons::{I, Icon},
    state::app,
    util::relative_time,
};

#[component]
pub fn AiTab() -> impl IntoView {
    let app = app();
    let ai = app.ai;
    ai.load();
    let editing = RwSignal::new(None::<Option<AiProvider>>); // Some(None) = new
    let testing = RwSignal::new(None::<i64>);
    let usage = RwSignal::new(Vec::<UsageRow>::new());
    spawn_local(async move {
        if let Ok(u) = api::ai_usage(30).await {
            usage.set(u);
        }
    });
    let test = move |id: i64| {
        testing.set(Some(id));
        spawn_local(async move {
            match api::test_ai_provider(id).await {
                Ok(t) if t.ok => {
                    ai.models.update(|m| {
                        m.insert(id, t.models.clone());
                    });
                    app.toast(t.message);
                }
                Ok(t) => app.error(t.message),
                Err(e) => app.error(e.message),
            }
            testing.set(None);
            if let Ok(p) = api::ai_providers().await {
                ai.providers.set(p);
            }
        });
    };
    let s = ai.settings;
    let set = move |f: Box<dyn FnOnce(&mut AiSettings)>| ai.update(app, f);

    view! {
        <section class="settings-section">
            <h3>"Providers"
                <button class="link" on:click=move |_| editing.set(Some(None))>"+ Add"</button></h3>
            <p class="muted">"Lumen talks to the AI provider you choose with your own key, or to a model running on your machine (Ollama). Keys are encrypted with the key in "<code>"secret.key"</code>" before they are stored and are never sent back to the browser."</p>
            <ul class="channel-list" role="list">
                {move || ai.providers.get().into_iter().map(|p| {
                    let id = p.id;
                    let p2 = p.clone();
                    view! {
                        <li class="channel">
                            <div class="channel-text">
                                <span>{p.name.clone()}</span>
                                <small>{p.kind.label()}" · "{p.base()}
                                    {(p.kind.needs_key() && !p.has_key).then(|| view! { " · " <span class="error">"no key"</span> })}
                                    {p.last_error.clone().map(|e| view! { " · " <span class="error">{e}</span> })}
                                </small>
                            </div>
                            <button class="button" disabled=move || testing.get().is_some() on:click=move |_| test(id)>
                                {move || if testing.get() == Some(id) { "Testing…" } else { "Test" }}</button>
                            <button class="icon-btn small" title="Edit" aria-label="Edit provider" on:click=move |_| editing.set(Some(Some(p2.clone())))><Icon i=I::Edit size=15 /></button>
                            <button class="icon-btn small" title="Delete" aria-label="Delete provider" on:click=move |_| {
                                spawn_local(async move {
                                    if let Err(e) = api::delete_ai_provider(id).await { app.error(e.message); }
                                    ai.load();
                                });
                            }><Icon i=I::Trash size=15 /></button>
                        </li>
                    }
                }).collect_view()}
            </ul>
            <Show when=move || ai.providers.with(|p| p.is_empty())>
                <p class="muted">"No provider yet. Add one to turn on summaries, translation and chat."</p>
            </Show>
            {move || editing.get().map(|p| view! { <ProviderForm existing=p on_done=Callback::new(move |saved: Option<i64>| {
                editing.set(None);
                ai.load();
                if let Some(id) = saved { test(id); }
            }) /> })}
        </section>

        <section class="settings-section">
            <h3>"Models"</h3>
            <p class="muted">"Pick a model for each task. Summaries and translation use the chat model unless you set one; a small, fast model works well for them."</p>
            {AiTask::ALL.into_iter().map(|task| view! { <ModelPicker task=task /> }).collect_view()}
        </section>

        <section class="settings-section">
            <h3>"Reading"</h3>
            <label class="setting">
                <span class="setting-text"><span>"Summarize entries automatically"</span><small>"Shows a summary at the top of each entry you open. Folders and feeds can override this."</small></span>
                <input type="checkbox" class="switch" role="switch" prop:checked=move || s.with(|s| s.auto_summary)
                    on:change=move |ev| { let v = event_target_checked(&ev); set(Box::new(move |s| s.auto_summary = v)); } />
            </label>
            <label class="setting">
                <span class="setting-text"><span>"Translate entries automatically"</span><small>"Entries in other languages are translated into the output language."</small></span>
                <input type="checkbox" class="switch" role="switch" prop:checked=move || s.with(|s| s.auto_translate)
                    on:change=move |ev| { let v = event_target_checked(&ev); set(Box::new(move |s| s.auto_translate = v)); } />
            </label>
            <label class="setting">
                <span class="setting-text"><span>"Translation layout"</span></span>
                <select on:change=move |ev| { let v = event_target_value(&ev) == "only"; set(Box::new(move |s| s.translation_mode = if v { TranslationMode::TranslationOnly } else { TranslationMode::Bilingual })); }>
                    <option value="bilingual" selected=move || s.with(|s| s.translation_mode == TranslationMode::Bilingual)>"Original and translation"</option>
                    <option value="only" selected=move || s.with(|s| s.translation_mode == TranslationMode::TranslationOnly)>"Translation only"</option>
                </select>
            </label>
            <label class="setting">
                <span class="setting-text"><span>"Output language"</span><small>"For summaries, translations and chat. Changing it clears cached translations."</small></span>
                <select on:change=move |ev| { let v = event_target_value(&ev); set(Box::new(move |s| s.output_language = v)); }>
                    {LANGUAGES.iter().map(|(tag, name)| {
                        let tag = *tag;
                        view! { <option value=tag selected=move || s.with(|s| s.output_language == tag)>{*name}</option> }
                    }).collect_view()}
                </select>
            </label>
            <label class="setting">
                <span class="setting-text"><span>"Send the AI summary to integrations"</span><small>"Used as the description by services that take one (Readwise, Notion…)."</small></span>
                <input type="checkbox" class="switch" role="switch" prop:checked=move || s.with(|s| s.summary_as_description)
                    on:change=move |ev| { let v = event_target_checked(&ev); set(Box::new(move |s| s.summary_as_description = v)); } />
            </label>
        </section>

        <section class="settings-section">
            <h3>"Chat"</h3>
            <label class="setting">
                <span class="setting-text"><span>"Panel style"</span></span>
                <select on:change=move |ev| { let v = event_target_value(&ev) == "fixed"; set(Box::new(move |s| s.panel_style = if v { PanelStyle::Fixed } else { PanelStyle::Floating })); }>
                    <option value="floating" selected=move || s.with(|s| s.panel_style == PanelStyle::Floating)>"Floating"</option>
                    <option value="fixed" selected=move || s.with(|s| s.panel_style == PanelStyle::Fixed)>"Fixed column"</option>
                </select>
            </label>
            <label class="setting">
                <span class="setting-text"><span>"Show the AI button"</span><small>"A round button in the bottom-right corner that opens the chat."</small></span>
                <input type="checkbox" class="switch" role="switch" prop:checked=move || s.with(|s| s.show_launcher_button)
                    on:change=move |ev| { let v = event_target_checked(&ev); set(Box::new(move |s| s.show_launcher_button = v)); } />
            </label>
            <label class="setting">
                <span class="setting-text"><span>"Follow replies while they stream"</span></span>
                <input type="checkbox" class="switch" role="switch" prop:checked=move || s.with(|s| s.autoscroll_streaming)
                    on:change=move |ev| { let v = event_target_checked(&ev); set(Box::new(move |s| s.autoscroll_streaming = v)); } />
            </label>
            <label class="stacked-field">
                <span>"About you"<small class="muted">{move || format!(" {}/{}", s.with(|s| s.personal_prompt.chars().count()), PERSONAL_PROMPT_MAX)}</small></span>
                <textarea rows="3" maxlength=PERSONAL_PROMPT_MAX.to_string() placeholder="e.g. I'm a backend developer; keep answers short and skip the basics."
                    prop:value=move || s.with(|s| s.personal_prompt.clone())
                    on:change=move |ev| { let v = event_target_value(&ev); set(Box::new(move |s| s.personal_prompt = v)); }></textarea>
                <small class="muted">"Added to every AI request."</small>
            </label>
            <label class="stacked-field">
                <span>"What “Sort by AI relevance” should favour"</span>
                <textarea rows="2" placeholder="e.g. Rust, databases and anything about self-hosting; less weight on product launches."
                    prop:value=move || s.with(|s| s.timeline_ranking_prompt.clone())
                    on:change=move |ev| { let v = event_target_value(&ev); set(Box::new(move |s| s.timeline_ranking_prompt = v)); }></textarea>
            </label>
        </section>

        <ShortcutsEditor />
        <TasksSection />
        <McpSection />
        <SpeechSection />
        <SemanticSection />

        <section class="settings-section">
            <h3>"Token use (last 30 days)"</h3>
            <p class="muted">"Counted from what providers report. Lumen has no credits or limits; your provider bills you directly."</p>
            <Show when=move || !usage.with(|u| u.is_empty()) fallback=|| view! { <p class="muted">"Nothing yet."</p> }>
                <table class="usage-table">
                    <thead><tr><th>"Model"</th><th>"Task"</th><th>"Requests"</th><th>"Input"</th><th>"Output"</th></tr></thead>
                    <tbody>
                        {move || usage.get().into_iter().map(|u| view! {
                            <tr><td>{u.model}<small class="muted">" · "{u.provider}</small></td><td>{u.task}</td>
                                <td>{u.requests}</td><td>{fmt_tokens(u.input_tokens)}</td><td>{fmt_tokens(u.output_tokens)}</td></tr>
                        }).collect_view()}
                    </tbody>
                </table>
            </Show>
        </section>
    }
}

fn fmt_tokens(n: i64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1e6)
    } else if n >= 1000 {
        format!("{:.1}k", n as f64 / 1e3)
    } else {
        n.to_string()
    }
}

#[component]
fn ModelPicker(task: AiTask) -> impl IntoView {
    let app = app();
    let ai = app.ai;
    let current = move || ai.settings.with(|s| s.models.clone().get_mut(task).clone());
    let list_id = format!("models-{task:?}");
    let list_id2 = list_id.clone();
    let placeholder = move || {
        let r = current();
        let kind = ai.providers.with(|p| {
            p.iter()
                .find(|x| Some(x.id) == r.provider_id)
                .map(|x| x.kind)
        });
        match (task, kind) {
            (AiTask::Summary | AiTask::Translation, _) if r.provider_id.is_none() => {
                "same as chat".to_string()
            }
            (_, Some(k)) => k.suggested_model(task).to_string(),
            _ => String::new(),
        }
    };
    view! {
        <div class="setting model-picker">
            <span class="setting-text"><span>{task.label()}</span></span>
            <select aria-label=format!("{} provider", task.label()) on:change=move |ev| {
                let v = event_target_value(&ev).parse::<i64>().ok();
                let kind = ai.providers.with_untracked(|p| p.iter().find(|x| Some(x.id) == v).map(|x| x.kind));
                ai.update(app, move |s| {
                    let m = s.models.get_mut(task);
                    m.provider_id = v;
                    if v.is_none() { m.model.clear(); }
                    else if m.model.trim().is_empty() {
                        m.model = kind.map(|k| k.suggested_model(task).to_string()).unwrap_or_default();
                    }
                });
            }>
                <option value="" selected=move || current().provider_id.is_none()>{match task { AiTask::Summary | AiTask::Translation => "Chat model", _ => "Off" }}</option>
                {move || ai.providers.get().into_iter().filter(|p| match task { AiTask::Embeddings => p.kind.has_embeddings(), AiTask::Transcription => p.kind.has_transcription(), _ => true }).map(|p| {
                    let id = p.id;
                    view! { <option value=id.to_string() selected=move || current().provider_id == Some(id)>{p.name}</option> }
                }).collect_view()}
            </select>
            <input type="text" list=list_id aria-label=format!("{} model", task.label()) placeholder=placeholder
                disabled=move || current().provider_id.is_none()
                prop:value=move || current().model
                on:change=move |ev| { let v = event_target_value(&ev).trim().to_string(); ai.update(app, move |s| s.models.get_mut(task).model = v); } />
            <datalist id=list_id2>
                {move || {
                    let pid = current().provider_id;
                    ai.models.with(|m| pid.and_then(|p| m.get(&p).cloned()).unwrap_or_default())
                        .into_iter().map(|m| view! { <option value=m></option> }).collect_view()
                }}
            </datalist>
        </div>
    }
}

#[component]
fn ProviderForm(existing: Option<AiProvider>, on_done: Callback<Option<i64>>) -> impl IntoView {
    let app = app();
    let id = existing.as_ref().map(|p| p.id);
    let has_key = existing.as_ref().is_some_and(|p| p.has_key);
    let kind = RwSignal::new(
        existing
            .as_ref()
            .map(|p| p.kind)
            .unwrap_or(ProviderKind::Anthropic),
    );
    let name = RwSignal::new(
        existing
            .as_ref()
            .map(|p| p.name.clone())
            .unwrap_or_default(),
    );
    let base = RwSignal::new(
        existing
            .as_ref()
            .and_then(|p| p.base_url.clone())
            .unwrap_or_default(),
    );
    let headers = RwSignal::new(
        existing
            .as_ref()
            .map(|p| p.headers.clone())
            .unwrap_or_default(),
    );
    let key = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let save = move |_| {
        let k = kind.get_untracked();
        let n = name.get_untracked();
        let input = AiProviderInput {
            kind: k,
            name: if n.trim().is_empty() {
                k.label().to_string()
            } else {
                n
            },
            base_url: Some(base.get_untracked()).filter(|b| !b.trim().is_empty()),
            headers: headers.get_untracked(),
            api_key: {
                let s = key.get_untracked();
                if s.is_empty() && id.is_some() {
                    None
                } else {
                    Some(s)
                }
            },
        };
        busy.set(true);
        spawn_local(async move {
            let r = match id {
                Some(id) => api::update_ai_provider(id, &input).await,
                None => api::create_ai_provider(&input).await,
            };
            busy.set(false);
            match r {
                Ok(p) => {
                    app.toast("Provider saved");
                    on_done.run(Some(p.id));
                }
                Err(e) => error.set(Some(e.message)),
            }
        });
    };
    view! {
        <div class="channel-form" role="group" aria-label="Provider">
            <label>"Type"
                <select disabled=id.is_some() on:change=move |ev| {
                    let v = event_target_value(&ev);
                    if let Some(k) = ProviderKind::ALL.into_iter().find(|k| k.as_str() == v) { kind.set(k); }
                }>
                    {ProviderKind::ALL.into_iter().map(|k| view! { <option value=k.as_str() selected=move || kind.get() == k>{k.label()}</option> }).collect_view()}
                </select>
            </label>
            <label>"Name"<input type="text" placeholder=move || kind.get().label() prop:value=move || name.get() on:input=move |ev| name.set(event_target_value(&ev)) /></label>
            <label>"API address"
                <input type="url" placeholder=move || kind.get().default_base_url().unwrap_or("https://…/v1") prop:value=move || base.get() on:input=move |ev| base.set(event_target_value(&ev)) />
            </label>
            <Show when=move || kind.get() != ProviderKind::Ollama>
                <label>{move || if kind.get().needs_key() { "API key" } else { "API key (if the server needs one)" }}
                    <input type="password" autocomplete="off"
                        placeholder=if has_key { "Stored — leave empty to keep it" } else { "" }
                        prop:value=move || key.get() on:input=move |ev| key.set(event_target_value(&ev)) />
                </label>
            </Show>
            <Show when=move || kind.get() == ProviderKind::Ollama>
                <p class="muted">"Ollama runs models on this machine; nothing is sent elsewhere. Install a model first, e.g. "<code>"ollama pull llama3.2"</code>". In Docker, use the host's address instead of localhost."</p>
            </Show>
            <fieldset class="headers">
                <legend>"Extra headers"<button class="link" type="button" on:click=move |_| headers.update(|h| h.push(HeaderPair::default()))>"+ Add"</button></legend>
                {move || (0..headers.with(|h| h.len())).map(|i| view! {
                    <div class="header-row">
                        <input type="text" placeholder="Name" aria-label="Header name" prop:value=move || headers.with(|h| h.get(i).map(|x| x.name.clone()).unwrap_or_default())
                            on:input=move |ev| { let v = event_target_value(&ev); headers.update(|h| if let Some(x) = h.get_mut(i) { x.name = v; }); } />
                        <input type="text" placeholder="Value" aria-label="Header value" prop:value=move || headers.with(|h| h.get(i).map(|x| x.value.clone()).unwrap_or_default())
                            on:input=move |ev| { let v = event_target_value(&ev); headers.update(|h| if let Some(x) = h.get_mut(i) { x.value = v; }); } />
                        <button class="icon-btn small" type="button" aria-label="Remove header" on:click=move |_| headers.update(|h| { if i < h.len() { h.remove(i); } })><Icon i=I::X size=14 /></button>
                    </div>
                }).collect_view()}
                <small class="muted">"Stored in plain text; put secrets in the API key field."</small>
            </fieldset>
            {move || error.get().map(|e| view! { <p class="error" role="alert">{e}</p> })}
            <div class="form-actions">
                <button class="button" on:click=move |_| on_done.run(None)>"Cancel"</button>
                <button class="button primary" disabled=move || busy.get() on:click=save>"Save and test"</button>
            </div>
        </div>
    }
}

#[component]
fn ShortcutsEditor() -> impl IntoView {
    let app = app();
    let ai = app.ai;
    let editing = RwSignal::new(None::<usize>);
    let add = move |_| {
        ai.update(app, |s| {
            s.shortcuts.push(AiShortcut {
                name: "New shortcut".into(),
                prompt: "…".into(),
                ..Default::default()
            })
        });
        editing.set(Some(ai.settings.with_untracked(|s| s.shortcuts.len() - 1)));
    };
    view! {
        <section class="settings-section">
            <h3>"AI shortcuts"<button class="link" on:click=add>"+ Add"</button></h3>
            <p class="muted">"Saved prompts. Run them from the reader toolbar, list menus, a hotkey, or by typing "<code>"/name"</code>" in chat."</p>
            <ul class="channel-list" role="list">
                {move || ai.settings.with(|s| s.shortcuts.clone()).into_iter().enumerate().map(|(i, sc)| view! {
                    <li class="channel">
                        <input type="checkbox" class="switch" role="switch" aria-label=format!("Enable {}", sc.name) prop:checked=sc.enabled
                            on:change=move |ev| { let v = event_target_checked(&ev); ai.update(app, move |s| if let Some(x) = s.shortcuts.get_mut(i) { x.enabled = v; }); } />
                        <span class="shortcut-icon" aria-hidden="true">{sc.icon.clone()}</span>
                        <div class="channel-text"><span>{sc.name.clone()}</span>
                            <small>{[sc.targets.entry.then_some("entry"), sc.targets.list.then_some("list")].into_iter().flatten().collect::<Vec<_>>().join(" · ")}
                                {(!sc.hotkey.is_empty()).then(|| format!(" · {}", sc.hotkey))}</small></div>
                        <button class="icon-btn small" title="Edit" aria-label="Edit shortcut" on:click=move |_| editing.set(if editing.get_untracked() == Some(i) { None } else { Some(i) })><Icon i=I::Edit size=15 /></button>
                        <button class="icon-btn small" title="Delete" aria-label="Delete shortcut" on:click=move |_| { editing.set(None); ai.update(app, move |s| { if i < s.shortcuts.len() { s.shortcuts.remove(i); } }); }><Icon i=I::Trash size=15 /></button>
                    </li>
                    {move || (editing.get() == Some(i)).then(|| view! { <ShortcutForm index=i /> })}
                }).collect_view()}
            </ul>
            <button class="link" on:click=move |_| { editing.set(None); ai.update(app, |s| s.shortcuts = default_shortcuts()); }>"Restore the default shortcuts"</button>
        </section>
    }
}

#[component]
fn ShortcutForm(index: usize) -> impl IntoView {
    let app = app();
    let ai = app.ai;
    let get = move |f: fn(&AiShortcut) -> String| {
        ai.settings
            .with(|s| s.shortcuts.get(index).map(f).unwrap_or_default())
    };
    let set = move |f: Box<dyn FnOnce(&mut AiShortcut)>| {
        ai.update(app, move |s| {
            if let Some(x) = s.shortcuts.get_mut(index) {
                f(x)
            }
        })
    };
    view! {
        <li class="channel-form shortcut-form">
            <div class="row">
                <label class="narrow">"Icon"<input type="text" maxlength="4" prop:value=move || get(|x| x.icon.clone()) on:change=move |ev| { let v = event_target_value(&ev); set(Box::new(move |x| x.icon = v)); } /></label>
                <label>"Name"<input type="text" prop:value=move || get(|x| x.name.clone()) on:change=move |ev| { let v = event_target_value(&ev); set(Box::new(move |x| x.name = v)); } /></label>
                <label>"Hotkey"<input type="text" placeholder="e.g. Alt+K" prop:value=move || get(|x| x.hotkey.clone()) on:change=move |ev| { let v = event_target_value(&ev); set(Box::new(move |x| x.hotkey = v)); } /></label>
            </div>
            <label>"Prompt"<textarea rows="3" prop:value=move || get(|x| x.prompt.clone()) on:change=move |ev| { let v = event_target_value(&ev); set(Box::new(move |x| x.prompt = v)); }></textarea></label>
            <div class="row">
                <label class="check"><input type="checkbox" prop:checked=move || ai.settings.with(|s| s.shortcuts.get(index).is_some_and(|x| x.targets.entry))
                    on:change=move |ev| { let v = event_target_checked(&ev); set(Box::new(move |x| x.targets.entry = v)); } />"In the reader and entry menu"</label>
                <label class="check"><input type="checkbox" prop:checked=move || ai.settings.with(|s| s.shortcuts.get(index).is_some_and(|x| x.targets.list))
                    on:change=move |ev| { let v = event_target_checked(&ev); set(Box::new(move |x| x.targets.list = v)); } />"In timeline menus"</label>
            </div>
        </li>
    }
}

/// MCP servers whose tools chat can use.
#[component]
pub fn McpSection() -> impl IntoView {
    let app = app();
    let ai = app.ai;
    let servers = RwSignal::new(Vec::<McpServer>::new());
    let editing = RwSignal::new(None::<Option<McpServer>>);
    let busy = RwSignal::new(None::<i64>);
    let reload = move || {
        spawn_local(async move {
            if let Ok(s) = api::mcp_servers().await {
                servers.set(s);
            }
        })
    };
    // Reload when AI settings change elsewhere (e.g. a sign-in finished).
    Effect::new(move |_| {
        ai.providers.track();
        reload();
    });
    let sign_in = move |id: i64| {
        let origin = window().location().origin().unwrap_or_default();
        spawn_local(async move {
            match api::start_mcp_oauth(id, &origin).await {
                Ok(r) => {
                    let _ = window().open_with_url_and_target(&r.authorize_url, "_blank");
                    app.toast("Finish signing in in the new window");
                }
                Err(e) => app.error(e.message),
            }
        });
    };
    view! {
        <section class="settings-section">
            <h3>"MCP servers"<button class="link" on:click=move |_| editing.set(Some(None))>"+ Add"</button></h3>
            <label class="setting">
                <span class="setting-text"><span>"Let chat use MCP tools"</span><small>"Tools from the servers below are offered to the model in chat and scheduled tasks."</small></span>
                <input type="checkbox" class="switch" role="switch" prop:checked=move || ai.settings.with(|s| s.mcp_enabled)
                    on:change=move |ev| { let v = event_target_checked(&ev); ai.update(app, move |s| s.mcp_enabled = v); } />
            </label>
            <ul class="channel-list" role="list">
                {move || servers.get().into_iter().map(|s| {
                    let id = s.id;
                    let s2 = s.clone();
                    let toggle = s.clone();
                    view! {
                        <li class="channel">
                            <input type="checkbox" class="switch" role="switch" aria-label=format!("Enable {}", s.name) prop:checked=s.enabled
                                on:change=move |ev| {
                                    let on = event_target_checked(&ev);
                                    let s = toggle.clone();
                                    spawn_local(async move {
                                        let input = McpServerInput { name: s.name.clone(), transport: s.transport, url: s.url.clone(), enabled: on, headers: None };
                                        if let Err(e) = api::update_mcp(s.id, &input).await { app.error(e.message); }
                                        reload();
                                    });
                                } />
                            <div class="channel-text">
                                <span>{s.name.clone()}</span>
                                <small>{format!("{} tools · {} resources · {} prompts", s.tools.len(), s.resource_count, s.prompt_count)}
                                    {s.signed_in.then_some(" · signed in")}
                                    {s.last_used_at.map(|t| format!(" · used {}", relative_time(t)))}
                                    {s.last_error.clone().map(|e| view! { " · " <span class="error">{e}</span> })}</small>
                            </div>
                            <button class="button" disabled=move || busy.get().is_some() on:click=move |_| {
                                busy.set(Some(id));
                                spawn_local(async move {
                                    match api::refresh_mcp(id).await {
                                        Ok(s) => app.toast(format!("{} tools available", s.tools.len())),
                                        Err(e) => app.error(e.message),
                                    }
                                    busy.set(None);
                                    reload();
                                });
                            }>{move || if busy.get() == Some(id) { "Connecting…" } else { "Refresh" }}</button>
                            {if s.signed_in {
                                view! { <button class="button" title="Forget the OAuth sign-in" on:click=move |_| spawn_local(async move {
                                    let _ = api::sign_out_mcp(id).await;
                                    reload();
                                })>"Sign out"</button> }.into_any()
                            } else {
                                view! { <button class="button" title="Sign in with OAuth" on:click=move |_| sign_in(id)>"Sign in"</button> }.into_any()
                            }}
                            <button class="icon-btn small" title="Edit" aria-label="Edit MCP server" on:click=move |_| editing.set(Some(Some(s2.clone())))><Icon i=I::Edit size=15 /></button>
                            <button class="icon-btn small" title="Delete" aria-label="Delete MCP server" on:click=move |_| {
                                spawn_local(async move { let _ = api::delete_mcp(id).await; reload(); });
                            }><Icon i=I::Trash size=15 /></button>
                        </li>
                    }
                }).collect_view()}
            </ul>
            {move || editing.get().map(|s| view! { <McpForm existing=s on_done=Callback::new(move |_| { editing.set(None); reload(); }) /> })}
        </section>
    }
}

#[component]
fn McpForm(existing: Option<McpServer>, on_done: Callback<()>) -> impl IntoView {
    let app = app();
    let id = existing.as_ref().map(|s| s.id);
    let name = RwSignal::new(
        existing
            .as_ref()
            .map(|s| s.name.clone())
            .unwrap_or_default(),
    );
    let url = RwSignal::new(existing.as_ref().map(|s| s.url.clone()).unwrap_or_default());
    let transport = RwSignal::new(existing.as_ref().map(|s| s.transport).unwrap_or_default());
    let header_names = existing
        .as_ref()
        .map(|s| s.header_names.clone())
        .unwrap_or_default();
    let headers = RwSignal::new(Vec::<HeaderPair>::new());
    let replace_headers = RwSignal::new(existing.is_none());
    let hint = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let preset = move |pid: String| {
        if let Some(p) = MCP_PRESETS.iter().find(|p| p.id == pid) {
            if p.id != "custom" {
                name.set(p.name.to_string());
                url.set(p.url.to_string());
                transport.set(p.transport);
            }
            hint.set(p.auth_hint.to_string());
            if p.auth_hint.starts_with("Authorization") && headers.with_untracked(|h| h.is_empty())
            {
                headers.set(vec![HeaderPair {
                    name: "Authorization".into(),
                    value: "Bearer ".into(),
                }]);
                replace_headers.set(true);
            }
        }
    };
    let save = move |_| {
        let input = McpServerInput {
            name: name.get_untracked(),
            transport: transport.get_untracked(),
            url: url.get_untracked(),
            enabled: true,
            headers: replace_headers
                .get_untracked()
                .then(|| headers.get_untracked()),
        };
        busy.set(true);
        spawn_local(async move {
            let r = match id {
                Some(id) => api::update_mcp(id, &input).await,
                None => api::create_mcp(&input).await,
            };
            busy.set(false);
            match r {
                Ok(s) => {
                    match &s.last_error {
                        Some(e) => app.error(format!("Saved, but couldn't connect: {e}")),
                        None => app.toast(format!("Connected; {} tools", s.tools.len())),
                    }
                    on_done.run(());
                }
                Err(e) => error.set(Some(e.message)),
            }
        });
    };
    view! {
        <div class="channel-form" role="group" aria-label="MCP server">
            {id.is_none().then(|| view! {
                <label>"Start from"
                    <select on:change=move |ev| preset(event_target_value(&ev))>
                        <option value="">"Choose…"</option>
                        {MCP_PRESETS.iter().map(|p| view! { <option value=p.id>{p.name}</option> }).collect_view()}
                    </select>
                </label>
            })}
            <label>"Name"<input type="text" prop:value=move || name.get() on:input=move |ev| name.set(event_target_value(&ev)) /></label>
            <label>"Server address"<input type="url" placeholder="https://example.com/mcp" prop:value=move || url.get() on:input=move |ev| url.set(event_target_value(&ev)) /></label>
            <label>"Transport"
                <select on:change=move |ev| transport.set(if event_target_value(&ev) == "sse" { McpTransport::Sse } else { McpTransport::StreamableHttp })>
                    <option value="http" selected=move || transport.get() == McpTransport::StreamableHttp>"Streamable HTTP"</option>
                    <option value="sse" selected=move || transport.get() == McpTransport::Sse>"HTTP + SSE (older servers)"</option>
                </select>
            </label>
            <fieldset class="headers">
                <legend>"Headers"
                    {move || replace_headers.get().then(|| view! { <button class="link" type="button" on:click=move |_| headers.update(|h| h.push(HeaderPair::default()))>"+ Add"</button> })}
                </legend>
                {move || (!replace_headers.get()).then(|| {
                    let names = header_names.clone();
                    view! {
                        <p class="muted">{if names.is_empty() { "None.".to_string() } else { format!("Stored: {}", names.join(", ")) }}
                            " "<button class="link" type="button" on:click=move |_| replace_headers.set(true)>"Replace"</button></p>
                    }
                })}
                {move || replace_headers.get().then(|| (0..headers.with(|h| h.len())).map(|i| view! {
                    <div class="header-row">
                        <input type="text" placeholder="Name" aria-label="Header name" prop:value=move || headers.with(|h| h.get(i).map(|x| x.name.clone()).unwrap_or_default())
                            on:input=move |ev| { let v = event_target_value(&ev); headers.update(|h| if let Some(x) = h.get_mut(i) { x.name = v; }); } />
                        <input type="password" autocomplete="off" placeholder="Value" aria-label="Header value" prop:value=move || headers.with(|h| h.get(i).map(|x| x.value.clone()).unwrap_or_default())
                            on:input=move |ev| { let v = event_target_value(&ev); headers.update(|h| if let Some(x) = h.get_mut(i) { x.value = v; }); } />
                        <button class="icon-btn small" type="button" aria-label="Remove header" on:click=move |_| headers.update(|h| { if i < h.len() { h.remove(i); } })><Icon i=I::X size=14 /></button>
                    </div>
                }).collect_view())}
                {move || (!hint.get().is_empty()).then(|| view! { <small class="muted">{hint.get()}</small> })}
                <small class="muted">"Header values are encrypted on the server and never shown again. For servers with an OAuth sign-in, save without headers and use “Sign in”."</small>
            </fieldset>
            {move || error.get().map(|e| view! { <p class="error" role="alert">{e}</p> })}
            <div class="form-actions">
                <button class="button" on:click=move |_| on_done.run(())>"Cancel"</button>
                <button class="button primary" disabled=move || busy.get() on:click=save>{move || if busy.get() { "Connecting…" } else { "Save and connect" }}</button>
            </div>
        </div>
    }
}

/// Minutes since midnight as `HH:MM`.
fn hhmm(m: u32) -> String {
    format!("{:02}:{:02}", m / 60, m % 60)
}

fn parse_hhmm(s: &str) -> Option<u32> {
    let (h, m) = s.split_once(':')?;
    let (h, m): (u32, u32) = (h.trim().parse().ok()?, m.trim().parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

const WEEKDAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

fn schedule_text(s: &TaskSchedule) -> String {
    match s {
        TaskSchedule::Once { at } => format!("Once, {}", crate::util::full_date(*at)),
        TaskSchedule::Daily { minute } => format!("Every day at {}", hhmm(*minute)),
        TaskSchedule::Weekly { weekday, minute } => format!(
            "Every {} at {}",
            WEEKDAYS[(*weekday as usize).min(6)],
            hhmm(*minute)
        ),
        TaskSchedule::Monthly { day, minute } => {
            format!("Monthly on day {day} at {}", hhmm(*minute))
        }
    }
}

/// The browser's offset from UTC in minutes (east positive).
fn tz_offset() -> i32 {
    -(js_sys::Date::new_0().get_timezone_offset() as i32)
}

/// Scheduled AI tasks.
#[component]
pub fn TasksSection() -> impl IntoView {
    let app = app();
    let tasks = RwSignal::new(Vec::<AiTaskDef>::new());
    let editing = RwSignal::new(None::<Option<AiTaskDef>>);
    let running = RwSignal::new(None::<i64>);
    let reload = move || {
        spawn_local(async move {
            if let Ok(t) = api::ai_tasks().await {
                tasks.set(t);
            }
        })
    };
    reload();
    let open_report = move |session: i64| {
        app.modal.set(crate::state::Modal::None);
        app.ai.chat.set(crate::ai::ChatView::Panel);
        app.ai.open_session(session);
    };
    view! {
        <section class="settings-section">
            <h3>"Scheduled tasks"<button class="link" on:click=move |_| editing.set(Some(None))>"+ Add"</button></h3>
            <p class="muted">"A prompt that runs on a schedule; each run writes a report you can read in the chat (and get by e-mail, ntfy or Telegram)."</p>
            <ul class="channel-list" role="list">
                {move || tasks.get().into_iter().map(|t| {
                    let id = t.id;
                    let t2 = t.clone();
                    let session = t.session_id;
                    view! {
                        <li class="channel">
                            <div class="channel-text">
                                <span>{t.name.clone()}<span class="badge">{match t.status { TaskStatus::Scheduled => "scheduled", TaskStatus::Paused => "paused", TaskStatus::Completed => "done" }}</span></span>
                                <small>{schedule_text(&t.schedule)}
                                    {t.next_run_at.filter(|_| t.status == TaskStatus::Scheduled).map(|n| format!(" · next {}", crate::util::full_date(n)))}
                                    {t.last_error.clone().map(|e| view! { " · " <span class="error">{e}</span> })}</small>
                            </div>
                            {session.map(|sid| view! { <button class="button" on:click=move |_| open_report(sid)>"Reports"</button> })}
                            <button class="button" disabled=move || running.get().is_some() on:click=move |_| {
                                running.set(Some(id));
                                spawn_local(async move {
                                    match api::run_ai_task(id).await {
                                        Ok(v) => {
                                            app.toast("Report written");
                                            if let Some(sid) = v.get("session_id").and_then(|s| s.as_i64()) { open_report(sid); }
                                        }
                                        Err(e) => app.error(e.message),
                                    }
                                    running.set(None);
                                    reload();
                                });
                            }>{move || if running.get() == Some(id) { "Running…" } else { "Run now" }}</button>
                            <button class="icon-btn small" title="Edit" aria-label="Edit task" on:click=move |_| editing.set(Some(Some(t2.clone())))><Icon i=I::Edit size=15 /></button>
                            <button class="icon-btn small" title="Delete" aria-label="Delete task" on:click=move |_| {
                                spawn_local(async move { let _ = api::delete_ai_task(id).await; reload(); });
                            }><Icon i=I::Trash size=15 /></button>
                        </li>
                    }
                }).collect_view()}
            </ul>
            <Show when=move || tasks.with(|t| t.is_empty())><p class="muted">"No tasks yet. Try “Every morning, summarise yesterday's unread entries in five bullets.”"</p></Show>
            {move || editing.get().map(|t| view! { <TaskForm existing=t on_done=Callback::new(move |_| { editing.set(None); reload(); }) /> })}
        </section>
    }
}

#[component]
fn TaskForm(existing: Option<AiTaskDef>, on_done: Callback<()>) -> impl IntoView {
    let app = app();
    let id = existing.as_ref().map(|t| t.id);
    let name = RwSignal::new(
        existing
            .as_ref()
            .map(|t| t.name.clone())
            .unwrap_or_default(),
    );
    let prompt = RwSignal::new(
        existing
            .as_ref()
            .map(|t| t.prompt.clone())
            .unwrap_or_default(),
    );
    let schedule = RwSignal::new(
        existing
            .as_ref()
            .map(|t| t.schedule.clone())
            .unwrap_or(TaskSchedule::Daily { minute: 9 * 60 }),
    );
    let paused = RwSignal::new(
        existing
            .as_ref()
            .is_some_and(|t| t.status == TaskStatus::Paused),
    );
    let channel_ids = RwSignal::new(
        existing
            .as_ref()
            .map(|t| t.channel_ids.clone())
            .unwrap_or_default(),
    );
    let channels = RwSignal::new(Vec::<Channel>::new());
    spawn_local(async move {
        if let Ok(c) = api::channels().await {
            channels.set(
                c.into_iter()
                    .filter(|c| c.kind != ChannelKind::WebPush)
                    .collect(),
            );
        }
    });
    let error = RwSignal::new(None::<String>);
    let minute = move || match schedule.get() {
        TaskSchedule::Daily { minute }
        | TaskSchedule::Weekly { minute, .. }
        | TaskSchedule::Monthly { minute, .. } => minute,
        TaskSchedule::Once { .. } => 9 * 60,
    };
    let set_kind = move |k: String| {
        let m = minute();
        schedule.set(match k.as_str() {
            "once" => TaskSchedule::Once {
                at: js_sys::Date::now() as i64 + 3_600_000,
            },
            "weekly" => TaskSchedule::Weekly {
                weekday: 0,
                minute: m,
            },
            "monthly" => TaskSchedule::Monthly { day: 1, minute: m },
            _ => TaskSchedule::Daily { minute: m },
        });
    };
    let preset = move |p: &str| {
        let tomorrow9 = {
            let d = js_sys::Date::new_0();
            d.set_date(d.get_date() + 1);
            d.set_hours(9);
            d.set_minutes(0);
            d.set_seconds(0);
            d.set_milliseconds(0);
            d.get_time() as i64
        };
        schedule.set(match p {
            "tomorrow" => TaskSchedule::Once { at: tomorrow9 },
            "daily6" => TaskSchedule::Daily { minute: 18 * 60 },
            "mon9" => TaskSchedule::Weekly {
                weekday: 0,
                minute: 9 * 60,
            },
            _ => TaskSchedule::Monthly {
                day: 1,
                minute: 9 * 60,
            },
        });
    };
    let kind = move || match schedule.get() {
        TaskSchedule::Once { .. } => "once",
        TaskSchedule::Daily { .. } => "daily",
        TaskSchedule::Weekly { .. } => "weekly",
        TaskSchedule::Monthly { .. } => "monthly",
    };
    let save = move |_| {
        let input = AiTaskInput {
            name: name.get_untracked(),
            prompt: prompt.get_untracked(),
            schedule: schedule.get_untracked(),
            tz_offset_min: tz_offset(),
            paused: paused.get_untracked(),
            channel_ids: channel_ids.get_untracked(),
        };
        spawn_local(async move {
            let r = match id {
                Some(id) => api::update_ai_task(id, &input).await,
                None => api::create_ai_task(&input).await,
            };
            match r {
                Ok(_) => {
                    app.toast("Task saved");
                    on_done.run(());
                }
                Err(e) => error.set(Some(e.message)),
            }
        });
    };
    view! {
        <div class="channel-form" role="group" aria-label="Scheduled task">
            <label>"Name"<input type="text" maxlength=TASK_NAME_MAX.to_string() prop:value=move || name.get() on:input=move |ev| name.set(event_target_value(&ev)) /></label>
            <label>"Prompt"<small class="muted">{move || format!(" {}/{}", prompt.with(|p| p.chars().count()), TASK_PROMPT_MAX)}</small>
                <textarea rows="3" maxlength=TASK_PROMPT_MAX.to_string() placeholder="Summarise yesterday's unread entries in five bullets, most important first."
                    prop:value=move || prompt.get() on:input=move |ev| prompt.set(event_target_value(&ev))></textarea></label>
            <div class="preset-row">
                <span class="muted">"Quick:"</span>
                <button class="chip" type="button" on:click=move |_| preset("tomorrow")>"Tomorrow 9:00"</button>
                <button class="chip" type="button" on:click=move |_| preset("daily6")>"Daily 18:00"</button>
                <button class="chip" type="button" on:click=move |_| preset("mon9")>"Mondays 9:00"</button>
                <button class="chip" type="button" on:click=move |_| preset("first9")>"1st of the month 9:00"</button>
            </div>
            <div class="row">
                <label>"Repeat"
                    <select on:change=move |ev| set_kind(event_target_value(&ev))>
                        {[("once", "Once"), ("daily", "Daily"), ("weekly", "Weekly"), ("monthly", "Monthly")].into_iter().map(|(v, l)| view! { <option value=v selected=move || kind() == v>{l}</option> }).collect_view()}
                    </select>
                </label>
                {move || match schedule.get() {
                    TaskSchedule::Once { at } => {
                        let d = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(at as f64));
                        let local = format!("{:04}-{:02}-{:02}T{:02}:{:02}", d.get_full_year(), d.get_month() + 1, d.get_date(), d.get_hours(), d.get_minutes());
                        view! {
                            <label>"When"<input type="datetime-local" prop:value=local on:change=move |ev| {
                                let v = js_sys::Date::new(&wasm_bindgen::JsValue::from_str(&event_target_value(&ev))).get_time();
                                if !v.is_nan() { schedule.set(TaskSchedule::Once { at: v as i64 }); }
                            } /></label>
                        }.into_any()
                    }
                    TaskSchedule::Weekly { weekday, minute } => view! {
                        <label>"Day"<select on:change=move |ev| { let w = event_target_value(&ev).parse().unwrap_or(0); schedule.set(TaskSchedule::Weekly { weekday: w, minute }); }>
                            {WEEKDAYS.iter().enumerate().map(|(i, d)| view! { <option value=i.to_string() selected=weekday as usize == i>{*d}</option> }).collect_view()}
                        </select></label>
                    }.into_any(),
                    TaskSchedule::Monthly { day, minute } => view! {
                        <label>"Day of month"<input type="number" min="1" max="28" prop:value=day.to_string()
                            on:change=move |ev| { let d = event_target_value(&ev).parse().unwrap_or(1u32).clamp(1, 28); schedule.set(TaskSchedule::Monthly { day: d, minute }); } /></label>
                    }.into_any(),
                    TaskSchedule::Daily { .. } => ().into_any(),
                }}
                <Show when=move || kind() != "once">
                    <label>"Time"<input type="time" prop:value=move || hhmm(minute()) on:change=move |ev| {
                        if let Some(m) = parse_hhmm(&event_target_value(&ev)) {
                            schedule.update(|s| match s {
                                TaskSchedule::Daily { minute } | TaskSchedule::Weekly { minute, .. } | TaskSchedule::Monthly { minute, .. } => *minute = m,
                                TaskSchedule::Once { .. } => {}
                            });
                        }
                    } /></label>
                </Show>
            </div>
            <Show when=move || !channels.with(|c| c.is_empty())>
                <fieldset class="headers"><legend>"Also send the report to"</legend>
                    {move || channels.get().into_iter().map(|c| {
                        let cid = c.id;
                        view! {
                            <label class="check"><input type="checkbox" prop:checked=move || channel_ids.with(|v| v.contains(&cid))
                                on:change=move |ev| { let on = event_target_checked(&ev); channel_ids.update(|v| { v.retain(|x| *x != cid); if on { v.push(cid); } }); } />
                                {c.name.clone()}<small class="muted">" · "{c.kind.label()}</small></label>
                        }
                    }).collect_view()}
                </fieldset>
            </Show>
            <label class="check"><input type="checkbox" prop:checked=move || paused.get() on:change=move |ev| paused.set(event_target_checked(&ev)) />"Paused"</label>
            {move || error.get().map(|e| view! { <p class="error" role="alert">{e}</p> })}
            <div class="form-actions">
                <button class="button" on:click=move |_| on_done.run(())>"Cancel"</button>
                <button class="button primary" on:click=save>"Save task"</button>
            </div>
        </div>
    }
}

/// Read aloud: browser voices, a provider's speech endpoint, or local Piper.
#[component]
pub fn SpeechSection() -> impl IntoView {
    let app = app();
    let ai = app.ai;
    let s = ai.settings;
    let browser_voices = RwSignal::new(Vec::<String>::new());
    let load_browser_voices = move || {
        if let Some(synth) = web_sys::window().and_then(|w| w.speech_synthesis().ok()) {
            use wasm_bindgen::JsCast;
            let mut v: Vec<String> = synth
                .get_voices()
                .iter()
                .filter_map(|v| v.dyn_into::<web_sys::SpeechSynthesisVoice>().ok())
                .map(|v| v.name())
                .collect();
            v.sort();
            browser_voices.set(v);
        }
    };
    load_browser_voices();
    // Voices load asynchronously in some browsers.
    set_timeout(load_browser_voices, std::time::Duration::from_millis(600));
    let piper = RwSignal::new(None::<Result<Vec<PiperVoice>, String>>);
    let piper_filter = RwSignal::new(String::new());
    let busy = RwSignal::new(None::<String>);
    let load_piper = move || {
        spawn_local(async move {
            piper.set(Some(api::piper_voices().await.map_err(|e| e.message)));
        })
    };
    let engine = move || s.with(|s| s.tts.engine);
    view! {
        <section class="settings-section">
            <h3>"Read aloud"</h3>
            <label class="setting">
                <span class="setting-text"><span>"Voice engine"</span><small>"Press ⇧⌘V or the speaker button in the reader."</small></span>
                <select on:change=move |ev| {
                    let v = match event_target_value(&ev).as_str() { "provider" => TtsEngine::Provider, "piper" => TtsEngine::Piper, _ => TtsEngine::Browser };
                    ai.update(app, move |s| { s.tts.engine = v; s.tts.voice.clear(); });
                    if v == TtsEngine::Piper { load_piper(); }
                }>
                    <option value="browser" selected=move || engine() == TtsEngine::Browser>"This browser's voices"</option>
                    <option value="provider" selected=move || engine() == TtsEngine::Provider>"An AI provider (OpenAI-compatible)"</option>
                    <option value="piper" selected=move || engine() == TtsEngine::Piper>"Piper (local, offline)"</option>
                </select>
            </label>
            {move || match engine() {
                TtsEngine::Browser => view! {
                    <label class="setting">
                        <span class="setting-text"><span>"Voice"</span></span>
                        <select on:change=move |ev| { let v = event_target_value(&ev); ai.update(app, move |s| s.tts.voice = v); }>
                            <option value="">"Default"</option>
                            {move || browser_voices.get().into_iter().map(|v| {
                                let v2 = v.clone();
                                let value = v.clone();
                                view! { <option value=value selected=move || s.with(|s| s.tts.voice == v2)>{v}</option> }
                            }).collect_view()}
                        </select>
                    </label>
                }.into_any(),
                TtsEngine::Provider => view! {
                    <div class="setting model-picker">
                        <span class="setting-text"><span>"Provider and model"</span><small>"e.g. OpenAI with gpt-4o-mini-tts or tts-1"</small></span>
                        <select aria-label="Speech provider" on:change=move |ev| { let v = event_target_value(&ev).parse::<i64>().ok(); ai.update(app, move |s| s.tts.provider.provider_id = v); }>
                            <option value="" selected=move || s.with(|s| s.tts.provider.provider_id.is_none())>"Choose…"</option>
                            {move || ai.providers.get().into_iter().filter(|p| p.kind != ProviderKind::Anthropic).map(|p| {
                                let id = p.id;
                                view! { <option value=id.to_string() selected=move || s.with(|s| s.tts.provider.provider_id == Some(id))>{p.name}</option> }
                            }).collect_view()}
                        </select>
                        <input type="text" aria-label="Speech model" placeholder="gpt-4o-mini-tts" prop:value=move || s.with(|s| s.tts.provider.model.clone())
                            on:change=move |ev| { let v = event_target_value(&ev).trim().to_string(); ai.update(app, move |s| s.tts.provider.model = v); } />
                    </div>
                    <label class="setting">
                        <span class="setting-text"><span>"Voice"</span></span>
                        <input type="text" placeholder="alloy" prop:value=move || s.with(|s| s.tts.voice.clone())
                            on:change=move |ev| { let v = event_target_value(&ev).trim().to_string(); ai.update(app, move |s| s.tts.voice = v); } />
                    </label>
                }.into_any(),
                TtsEngine::Piper => {
                    if piper.get_untracked().is_none() { load_piper(); }
                    view! {
                        <label class="setting">
                            <span class="setting-text"><span>"Piper program"</span><small>"Install Piper on the machine running Lumen (it isn't bundled). Leave empty to use “piper” from PATH."</small></span>
                            <input type="text" placeholder="piper" prop:value=move || s.with(|s| s.tts.piper_path.clone())
                                on:change=move |ev| { let v = event_target_value(&ev).trim().to_string(); ai.update(app, move |s| s.tts.piper_path = v); } />
                        </label>
                        <div class="piper-voices">
                            <input type="search" placeholder="Filter voices (e.g. en_GB, de, medium)" aria-label="Filter voices"
                                prop:value=move || piper_filter.get() on:input=move |ev| piper_filter.set(event_target_value(&ev)) />
                            {move || match piper.get() {
                                None => view! { <p class="muted">"Loading the voice list…"</p> }.into_any(),
                                Some(Err(e)) => view! { <p class="error">{e}</p> }.into_any(),
                                Some(Ok(list)) => {
                                    let f = piper_filter.get().to_lowercase();
                                    let mut shown: Vec<PiperVoice> = list.into_iter().filter(|v| f.is_empty() || v.key.to_lowercase().contains(&f)).collect();
                                    shown.sort_by_key(|v| !v.installed);
                                    view! {
                                        <ul class="channel-list" role="list">
                                            {shown.into_iter().take(40).map(|v| {
                                                let key = v.key.clone();
                                                let k2 = key.clone();
                                                let k3 = key.clone();
                                                let k4 = key.clone();
                                                view! {
                                                    <li class="channel">
                                                        <input type="radio" name="piper-voice" aria-label=format!("Use {}", v.key) disabled=!v.installed
                                                            prop:checked=move || s.with(|s| s.tts.voice == k4)
                                                            on:change=move |_| { let k = k3.clone(); ai.update(app, move |s| s.tts.voice = k); } />
                                                        <div class="channel-text"><span>{v.key.clone()}</span>
                                                            <small>{format!("{} · {} · {:.0} MB", v.language, v.quality, v.size_bytes as f64 / 1e6)}</small></div>
                                                        {if v.installed {
                                                            view! { <button class="button" on:click=move |_| {
                                                                let k = k2.clone();
                                                                spawn_local(async move { let _ = api::remove_voice(&k).await; load_piper(); });
                                                            }>"Remove"</button> }.into_any()
                                                        } else {
                                                            let label_key = key.clone();
                                                            view! { <button class="button" disabled=move || busy.get().is_some() on:click=move |_| {
                                                                let k = key.clone();
                                                                busy.set(Some(k.clone()));
                                                                spawn_local(async move {
                                                                    match api::install_voice(&k).await {
                                                                        Ok(()) => { app.toast("Voice downloaded"); ai.update(app, move |s| s.tts.voice = k); }
                                                                        Err(e) => app.error(e.message),
                                                                    }
                                                                    busy.set(None);
                                                                    load_piper();
                                                                });
                                                            }>{move || if busy.get().as_deref() == Some(label_key.as_str()) { "Downloading…" } else { "Download" }}</button> }.into_any()
                                                        }}
                                                    </li>
                                                }
                                            }).collect_view()}
                                        </ul>
                                    }.into_any()
                                }
                            }}
                            <small class="muted">"Voices come from the Piper voice collection on Hugging Face and are stored in the data folder."</small>
                        </div>
                    }.into_any()
                }
            }}
        </section>
    }
}

/// Embeddings for "related entries" and searching by meaning.
#[component]
pub fn SemanticSection() -> impl IntoView {
    let app = app();
    let ai = app.ai;
    let status = RwSignal::new(None::<SemanticStatus>);
    let reload = move || {
        spawn_local(async move {
            if let Ok(s) = api::semantic_status().await {
                status.set(Some(s));
            }
        })
    };
    reload();
    view! {
        <section class="settings-section">
            <h3>"Semantic search"</h3>
            <label class="setting">
                <span class="setting-text"><span>"Index entries for search by meaning"</span>
                    <small>"Needs an embeddings model above (Ollama’s nomic-embed-text works offline). Search then finds entries by meaning as well as words, and the reader shows related entries."</small></span>
                <input type="checkbox" class="switch" role="switch" prop:checked=move || ai.settings.with(|s| s.semantic_index)
                    disabled=move || !ai.ready(AiTask::Embeddings)
                    on:change=move |ev| { let v = event_target_checked(&ev); ai.update(app, move |s| s.semantic_index = v); } />
            </label>
            {move || status.get().map(|st| view! {
                <div class="setting">
                    <span class="setting-text"><span>{match &st.model { Some(m) => format!("{} of {} entries indexed with {m}", st.indexed, st.total), None => "No embeddings model chosen.".to_string() }}</span>
                        <small>"New entries are indexed in the background, a batch a minute."</small></span>
                    <button class="button" on:click=move |_| reload()>"Update"</button>
                    <button class="button" on:click=move |_| spawn_local(async move {
                        if api::semantic_reindex().await.is_ok() { app.toast("The index will be rebuilt in the background"); }
                        reload();
                    })>"Rebuild"</button>
                </div>
            })}
        </section>
    }
}
