//! Settings › AI: providers (your own keys or a local model), the model for
//! each task, reading and chat behaviour, shortcuts and token use.

use leptos::{prelude::*, task::spawn_local};
use lumen_types::*;

use crate::{
    ai::LANGUAGES,
    api,
    icons::{I, Icon},
    state::app,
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
                {move || ai.providers.get().into_iter().filter(|p| task != AiTask::Embeddings || p.kind.has_embeddings()).map(|p| {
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
