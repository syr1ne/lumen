//! The rules editor: a list of rules on the left, the selected rule on the
//! right (trigger, scope, OR-of-AND conditions, operations), with test,
//! run-on-existing, import/export and conflict handling.

use leptos::{prelude::*, task::spawn_local};
use lumen_types::*;
use wasm_bindgen::JsCast;

use crate::{
    api,
    i18n::t,
    icons::{I, Icon},
    state::{Modal, app, folder_options},
    tf,
    util::copy_to_clipboard,
};

fn new_rule() -> RuleInput {
    RuleInput {
        name: t("New rule"),
        enabled: true,
        operations: vec![Operation::MarkRead],
        ..Default::default()
    }
}

fn op_key(op: &Operation) -> &'static str {
    match op {
        Operation::FullText => "full_text",
        Operation::SourceContent => "source_content",
        Operation::Notify => "notify",
        Operation::MarkRead => "mark_read",
        Operation::Block => "block",
        Operation::Star => "star",
        Operation::ReadLater => "read_later",
        Operation::Rewrite { .. } => "rewrite",
        Operation::Webhook { .. } => "webhook",
        Operation::Summarize => "summarize",
        Operation::Translate { .. } => "translate",
    }
}

const SIMPLE_OPS: [(Operation, &str); 8] = [
    (Operation::MarkRead, "Mark as read (silence)"),
    (Operation::Star, "Star"),
    (Operation::ReadLater, "Add to Read later"),
    (Operation::Block, "Hide from every list"),
    (Operation::FullText, "Fetch the full article"),
    (Operation::SourceContent, "Open the website instead"),
    (Operation::Notify, "Notify me"),
    (Operation::Summarize, "Summarize with AI"),
];

fn summary(r: &Rule) -> String {
    let n = r.operations.len();
    let what = if n == 1 {
        t("1 action")
    } else {
        tf!("{n} actions", n = n)
    };
    let when = match r.trigger {
        RuleTrigger::NewEntry => t("new entries"),
        RuleTrigger::Starred => t("when starred"),
    };
    format!("{what} · {when}")
}

fn parse_field(s: &str) -> Field {
    serde_json::from_value(serde_json::Value::String(s.into())).unwrap_or(Field::EntryTitle)
}
fn parse_op(s: &str) -> Op {
    serde_json::from_value(serde_json::Value::String(s.into())).unwrap_or(Op::Contains)
}
fn key_of<T: serde::Serialize>(v: &T) -> String {
    serde_json::to_value(v)
        .ok()
        .and_then(|v| v.as_str().map(String::from))
        .unwrap_or_default()
}

/// Which rule is being edited.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Selection {
    None,
    New,
    Rule(i64),
}

#[component]
pub fn RulesDialog() -> impl IntoView {
    let app = app();
    let rules = RwSignal::new(Vec::<Rule>::new());
    let selected = RwSignal::new(Selection::None);
    let draft = RwSignal::new(None::<RuleInput>);
    let original = RwSignal::new(None::<RuleInput>);
    let conflict = RwSignal::new(false);
    let test_result = RwSignal::new(None::<Result<RuleTestResult, String>>);
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    // Bumped when the form's shape changes (not on every keystroke, so inputs keep focus).
    let form_gen = RwSignal::new(0u64);

    // Selecting a rule copies it into the draft.
    let select_now = move |sel: Selection| {
        let input = match sel {
            Selection::None => None,
            Selection::New => Some(new_rule()),
            Selection::Rule(id) => {
                rules.with_untracked(|l| l.iter().find(|r| r.id == id).map(RuleInput::from))
            }
        };
        selected.set(sel);
        original.set(if sel == Selection::New {
            None
        } else {
            input.clone()
        });
        draft.set(input);
        conflict.set(false);
        test_result.set(None);
        error.set(None);
        form_gen.update(|g| *g += 1);
    };
    let load = move |then_select: Option<Selection>| {
        spawn_local(async move {
            match api::rules().await {
                Ok(list) => {
                    let first = list.first().map(|r| r.id);
                    rules.set(list);
                    let sel = then_select
                        .unwrap_or_else(|| first.map_or(Selection::None, Selection::Rule));
                    select_now(sel);
                }
                Err(e) => app.error(tf!("Couldn't load rules: {error}", error = e)),
            }
        });
    };
    let dirty = move || {
        draft.with(|d| d.is_some())
            && (selected.get() == Selection::New || draft.get() != original.get())
    };
    let select = move |sel: Selection| {
        if dirty()
            && !window()
                .confirm_with_message(&t("Discard your unsaved changes to this rule?"))
                .unwrap_or(false)
        {
            return;
        }
        select_now(sel);
    };
    load(None);

    let edit = move |f: Box<dyn FnOnce(&mut RuleInput)>| {
        draft.update(|d| {
            if let Some(d) = d {
                f(d);
            }
        });
        test_result.set(None);
    };

    let save = move |force: bool| {
        let Some(mut d) = draft.get_untracked() else {
            return;
        };
        if force {
            d.updated_at = None;
        }
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            let result = match selected.get_untracked() {
                Selection::Rule(id) => api::update_rule(id, &d).await,
                _ => api::create_rule(&d).await,
            };
            busy.set(false);
            match result {
                Ok(r) => {
                    app.toast(t("Rule saved"));
                    original.set(Some(RuleInput::from(&r)));
                    draft.set(Some(RuleInput::from(&r)));
                    form_gen.update(|g| *g += 1);
                    conflict.set(false);
                    let id = r.id;
                    load(Some(Selection::Rule(id)));
                }
                Err(e) if e.status == 409 => conflict.set(true),
                Err(e) => error.set(Some(e.message)),
            }
        });
    };

    let test = move |_| {
        let Some(d) = draft.get_untracked() else {
            return;
        };
        test_result.set(None);
        spawn_local(async move {
            test_result.set(Some(api::test_rule(&d).await.map_err(|e| e.message)));
        });
    };

    let run_existing = move |_| {
        let Selection::Rule(id) = selected.get_untracked() else {
            return;
        };
        if !window()
            .confirm_with_message(&t("Apply this rule to your most recent 5,000 entries? Read, star, read-later and hide changes can't be undone in one step."))
            .unwrap_or(false)
        {
            return;
        }
        busy.set(true);
        spawn_local(async move {
            busy.set(false);
            match api::run_rule(id).await {
                Ok(r) => {
                    app.toast(tf!(
                        "Applied to {matched} of {checked} entries",
                        matched = r.matched,
                        checked = r.checked
                    ));
                    app.reload_tree();
                    app.reload_entries();
                }
                Err(e) => app.error(e.message),
            }
        });
    };

    let remove = move |_| {
        let Selection::Rule(id) = selected.get_untracked() else {
            select_now(Selection::None);
            return;
        };
        if !window()
            .confirm_with_message(&t("Delete this rule?"))
            .unwrap_or(false)
        {
            return;
        }
        spawn_local(async move {
            match api::delete_rule(id).await {
                Ok(()) => {
                    app.toast(t("Rule deleted"));
                    load(None);
                }
                Err(e) => app.error(e.message),
            }
        });
    };

    let import_text = move |text: String| {
        let parsed: Result<Vec<RuleInput>, _> = serde_json::from_str::<Vec<RuleInput>>(&text)
            .or_else(|_| serde_json::from_str::<RuleInput>(&text).map(|r| vec![r]));
        match parsed {
            Ok(list) => spawn_local(async move {
                match api::import_rules(&list).await {
                    Ok(_) => {
                        app.toast(if list.len() == 1 {
                            t("Imported 1 rule")
                        } else {
                            tf!("Imported {n} rules", n = list.len())
                        });
                        load(None);
                    }
                    Err(e) => app.error(tf!("Import failed: {error}", error = e.message)),
                }
            }),
            Err(e) => app.error(tf!("That isn't a Lumen rules file: {error}", error = e)),
        }
    };
    let on_file = move |ev: web_sys::Event| {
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
            match wasm_bindgen_futures::JsFuture::from(file.text()).await {
                Ok(v) => import_text(v.as_string().unwrap_or_default()),
                Err(_) => app.error(t("Couldn't read the file")),
            }
        });
    };
    let paste = move |_| {
        let clip = window().navigator().clipboard();
        spawn_local(async move {
            match wasm_bindgen_futures::JsFuture::from(clip.read_text()).await {
                Ok(v) => import_text(v.as_string().unwrap_or_default()),
                Err(_) => app.error(t("Couldn't read the clipboard")),
            }
        });
    };
    let copy_rule = move |_| {
        if let Some(mut d) = draft.get_untracked() {
            d.updated_at = None;
            d.sort_order = None;
            copy_to_clipboard(&serde_json::to_string_pretty(&d).unwrap_or_default());
            app.toast(t("Rule copied as JSON"));
        }
    };

    view! {
        <div class="modal-backdrop" on:click=move |ev| {
            if ev.target() == ev.current_target() && (!dirty() || window().confirm_with_message(&t("Discard your unsaved changes?")).unwrap_or(false)) {
                app.modal.set(Modal::None);
            }
        }>
            <div class="modal rules-modal" role="dialog" aria-modal="true" aria-label=t("Rules")
                on:keydown=move |ev| {
                    if ev.key() == "Escape" && (!dirty() || window().confirm_with_message(&t("Discard your unsaved changes?")).unwrap_or(false)) {
                        app.modal.set(Modal::None);
                    }
                }>
                <header class="modal-head">
                    <h2>{t("Rules")}</h2>
                    <button class="icon-btn" aria-label=t("Close") on:click=move |_| {
                        if !dirty() || window().confirm_with_message(&t("Discard your unsaved changes?")).unwrap_or(false) { app.modal.set(Modal::None); }
                    }><Icon i=I::X /></button>
                </header>
                <div class="rules">
                    <aside class="rules-list">
                        <div class="rules-tools">
                            <button class="button primary" on:click=move |_| select(Selection::New)><Icon i=I::Plus size=15 />{t("New rule")}</button>
                        </div>
                        <ul role="listbox" aria-label=t("Rules")>
                            {move || rules.get().into_iter().map(|r| {
                                let id = r.id;
                                let sum = summary(&r);
                                view! {
                                    <li role="option" class="rule-item" class:active=move || selected.get() == Selection::Rule(id)
                                        aria-selected=move || (selected.get() == Selection::Rule(id)).to_string()
                                        class:disabled=!r.enabled on:click=move |_| select(Selection::Rule(id))>
                                        <span class="rule-name">{r.name.clone()}</span>
                                        <small>{if r.enabled { sum } else { tf!("Off · {summary}", summary = sum) }}</small>
                                    </li>
                                }
                            }).collect_view()}
                            <Show when=move || selected.get() == Selection::New>
                                <li role="option" class="rule-item active" aria-selected="true"><span class="rule-name">{t("New rule")}</span><small>{t("Not saved yet")}</small></li>
                            </Show>
                        </ul>
                        <Show when=move || rules.with(|l| l.is_empty()) && selected.get() != Selection::New>
                            <p class="muted rules-empty">{t("Rules act on entries automatically: hide ads, star releases, mark noisy feeds read, notify you, or send entries to a webhook.")}</p>
                        </Show>
                        <div class="rules-io">
                            <label class="link">{t("Import…")}<input type="file" accept=".json,application/json" class="visually-hidden" on:change=on_file /></label>
                            <button class="link" on:click=paste>{t("Paste")}</button>
                            <a class="link" href="/api/rules/export" download="lumen-rules.json">{t("Export all")}</a>
                        </div>
                    </aside>
                    <section class="rule-editor">
                        {move || { form_gen.get(); match draft.get_untracked() {
                            None => view! { <p class="muted rules-pick">{t("Pick a rule, or create one.")}</p> }.into_any(),
                            Some(d) => view! {
                                <RuleForm draft=d edit=edit regen=form_gen />
                                <Show when=move || conflict.get()>
                                    <div class="conflict" role="alert">
                                        <p>{t("This rule was changed somewhere else since you opened it.")}</p>
                                        <button class="button" on:click=move |_| load(Some(selected.get_untracked()))>{t("Load the latest")}</button>
                                        <button class="button danger" on:click=move |_| save(true)>{t("Save mine anyway")}</button>
                                    </div>
                                </Show>
                                {move || error.get().map(|e| view! { <p class="error" role="alert">{e}</p> })}
                                {move || test_result.get().map(|r| match r {
                                    Ok(res) => view! {
                                        <div class="test-result">
                                            <p>{tf!("Matches {matched} of the last {checked} entries.", matched = res.matched, checked = res.checked)}</p>
                                            <ul>{res.samples.into_iter().map(|(_, title)| view! { <li>{title}</li> }).collect_view()}</ul>
                                        </div>
                                    }.into_any(),
                                    Err(e) => view! { <p class="error">{e}</p> }.into_any(),
                                })}
                                <footer class="rule-actions">
                                    <button class="button danger" on:click=remove>{move || if selected.get() == Selection::New { t("Discard") } else { t("Delete") }}</button>
                                    <button class="button" on:click=copy_rule title=t("Copy this rule as JSON to share it")>{t("Copy")}</button>
                                    <span class="spacer-flex"></span>
                                    <button class="button" on:click=test>{t("Test on recent entries")}</button>
                                    <button class="button" disabled=move || !matches!(selected.get(), Selection::Rule(_)) || dirty() || busy.get()
                                        title=t("Apply to existing entries (save first)") on:click=run_existing>{t("Run on existing")}</button>
                                    <button class="button primary" disabled=move || !dirty() || busy.get() on:click=move |_| save(false)>{t("Save")}</button>
                                </footer>
                            }.into_any(),
                        }}}
                    </section>
                </div>
            </div>
        </div>
    }
}

type Edit = Box<dyn FnOnce(&mut RuleInput)>;

#[component]
fn RuleForm(
    draft: RuleInput,
    edit: impl Fn(Edit) + Copy + Send + Sync + 'static,
    regen: RwSignal<u64>,
) -> impl IntoView {
    let app = app();
    // Structural edits redraw the form.
    let edit_s = move |f: Edit| {
        edit(f);
        regen.update(|g| *g += 1);
    };
    let has = |d: &RuleInput, key: &str| d.operations.iter().any(|o| op_key(o) == key);
    let rewrite_rules = draft.operations.iter().find_map(|o| match o {
        Operation::Rewrite { rules } => Some(rules.clone()),
        _ => None,
    });
    let webhook_urls = draft.operations.iter().find_map(|o| match o {
        Operation::Webhook { urls } => Some(urls.join("\n")),
        _ => None,
    });
    let translate_lang = draft.operations.iter().find_map(|o| match o {
        Operation::Translate { language } => Some(language.clone()),
        _ => None,
    });
    let scope_value = match draft.scope {
        RuleScope::All => String::new(),
        RuleScope::Folder { id } => id.to_string(),
    };
    let groups = draft.conditions.any.clone();
    let wants_notify = has(&draft, "notify");
    let notif_perm = RwSignal::new(crate::notifications::permission());
    view! {
        <div class="rule-form">
            <div class="rule-head">
                <input class="rule-title" type="text" aria-label=t("Rule name") prop:value=draft.name.clone()
                    on:input=move |ev| { let v = event_target_value(&ev); edit(Box::new(move |d| d.name = v)); } />
                <label class="radio"><input type="checkbox" class="switch" role="switch" prop:checked=draft.enabled
                    on:change=move |ev| { let v = event_target_checked(&ev); edit(Box::new(move |d| d.enabled = v)); } />{t("On")}</label>
            </div>

            <div class="rule-row">
                <span class="rule-label">{t("When")}</span>
                <select aria-label=t("Trigger") on:change=move |ev| {
                    let v = event_target_value(&ev);
                    edit(Box::new(move |d| d.trigger = if v == "starred" { RuleTrigger::Starred } else { RuleTrigger::NewEntry }));
                }>
                    <option value="new_entry" selected=draft.trigger == RuleTrigger::NewEntry>{t("a new entry arrives")}</option>
                    <option value="starred" selected=draft.trigger == RuleTrigger::Starred>{t("I star an entry")}</option>
                </select>
                <span class="rule-label">{t("in")}</span>
                <select aria-label=t("Scope") on:change=move |ev| {
                    let v = event_target_value(&ev);
                    edit(Box::new(move |d| d.scope = v.parse().map(|id| RuleScope::Folder { id }).unwrap_or(RuleScope::All)));
                }>
                    <option value="" selected=scope_value.is_empty()>{t("all subscriptions")}</option>
                    {app.tree.with_untracked(folder_options).into_iter().map(|(id, name, depth)| {
                        let sel = scope_value == id.to_string();
                        view! { <option value=id.to_string() selected=sel>{format!("{}{}", "\u{2003}".repeat(depth), name)}</option> }
                    }).collect_view()}
                </select>
            </div>

            <h3 class="subhead">{t("If")}</h3>
            <ConditionsEditor groups=groups
                edit=move |f: CondEdit| edit(Box::new(move |d| f(&mut d.conditions)))
                edit_s=move |f: CondEdit| edit_s(Box::new(move |d| f(&mut d.conditions))) />

            <h3 class="subhead">{t("Then")}</h3>
            <div class="ops">
                {SIMPLE_OPS.iter().map(|(op, label)| {
                    let key = op_key(op);
                    let op = op.clone();
                    view! {
                        <label class="op"><input type="checkbox" prop:checked=has(&draft, key)
                            on:change=move |ev| {
                                let on = event_target_checked(&ev);
                                let op = op.clone();
                                edit_s(Box::new(move |d| {
                                    d.operations.retain(|o| op_key(o) != key);
                                    if on { d.operations.push(op); }
                                }));
                            } />{t(label)}</label>
                    }
                }).collect_view()}
                {(wants_notify && notif_perm.get_untracked() != "granted").then(|| view! {
                    <p class="hint-row">
                        {move || match notif_perm.get().as_str() {
                            "denied" => t("The browser blocks notifications for Lumen; you'll still see them in the app."),
                            "unsupported" => t("This browser can't show system notifications; you'll see them in the app."),
                            _ => t("Allow system notifications to see them while Lumen is in the background."),
                        }}
                        <Show when=move || notif_perm.get() == "default">
                            <button class="link" on:click=move |_| crate::notifications::request_permission(move |p| notif_perm.set(p))>{t("Allow")}</button>
                        </Show>
                    </p>
                })}
                <label class="op"><input type="checkbox" prop:checked=rewrite_rules.is_some()
                    on:change=move |ev| {
                        let on = event_target_checked(&ev);
                        edit_s(Box::new(move |d| {
                            d.operations.retain(|o| op_key(o) != "rewrite");
                            if on { d.operations.push(Operation::Rewrite { rules: vec![Rewrite { from: String::new(), to: String::new(), regex: false, target: RewriteTarget::All }] }); }
                        }));
                    } />{t("Rewrite text")}</label>
                {rewrite_rules.map(|rules| view! {
                    <div class="op-detail">
                        {rules.into_iter().enumerate().map(|(i, r)| view! { <RewriteRow i=i rw=r edit=edit edit_s=edit_s /> }).collect_view()}
                        <button class="link" on:click=move |_| edit_s(Box::new(|d| {
                            for o in d.operations.iter_mut() { if let Operation::Rewrite { rules } = o { rules.push(Rewrite { from: String::new(), to: String::new(), regex: false, target: RewriteTarget::All }); } }
                        }))>{t("+ Add a replacement")}</button>
                    </div>
                })}
                <label class="op"><input type="checkbox" prop:checked=translate_lang.is_some()
                    on:change=move |ev| {
                        let on = event_target_checked(&ev);
                        edit_s(Box::new(move |d| {
                            d.operations.retain(|o| op_key(o) != "translate");
                            if on { d.operations.push(Operation::Translate { language: String::new() }); }
                        }));
                    } />{t("Translate with AI")}</label>
                {translate_lang.map(|lang| view! {
                    <div class="op-detail">
                        <select aria-label=t("Translate into") on:change=move |ev| {
                            let v = event_target_value(&ev);
                            edit(Box::new(move |d| for o in d.operations.iter_mut() {
                                if let Operation::Translate { language } = o { *language = v.clone(); }
                            }));
                        }>
                            {crate::ai::LANGUAGES.iter().map(|(tag, name)| {
                                let label = if tag.is_empty() { t("The AI output language") } else { (*name).to_string() };
                                view! { <option value=*tag selected=lang == *tag>{label}</option> }
                            }).collect_view()}
                        </select>
                        <small class="muted">{t("Needs an AI provider (Settings → AI). Runs in the background as entries arrive.")}</small>
                    </div>
                })}
                <label class="op"><input type="checkbox" prop:checked=webhook_urls.is_some()
                    on:change=move |ev| {
                        let on = event_target_checked(&ev);
                        edit_s(Box::new(move |d| {
                            d.operations.retain(|o| op_key(o) != "webhook");
                            if on { d.operations.push(Operation::Webhook { urls: vec![] }); }
                        }));
                    } />{t("Send to webhooks")}</label>
                {webhook_urls.map(|urls| view! {
                    <div class="op-detail">
                        <textarea rows="3" placeholder=t("https://example.com/hook (one per line)") aria-label=t("Webhook URLs") prop:value=urls
                            on:change=move |ev| {
                                let v = event_target_value(&ev);
                                edit(Box::new(move |d| {
                                    for o in d.operations.iter_mut() {
                                        if let Operation::Webhook { urls } = o {
                                            *urls = v.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect();
                                        }
                                    }
                                }));
                            }></textarea>
                        <small class="muted">{t("Lumen POSTs JSON with the entry, its feed and its view.")}</small>
                    </div>
                })}
            </div>
        </div>
    }
}

/// An edit to a set of conditions.
pub type CondEdit = Box<dyn FnOnce(&mut Conditions)>;

/// OR-of-AND condition groups (rules and smart folders). `edit` changes a
/// value; `edit_s` changes the shape and redraws.
#[component]
pub fn ConditionsEditor(
    groups: Vec<Vec<Condition>>,
    edit: impl Fn(CondEdit) + Copy + Send + Sync + 'static,
    edit_s: impl Fn(CondEdit) + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let empty = groups.is_empty();
    let blank = || Condition {
        field: Field::EntryTitle,
        op: Op::Contains,
        value: String::new(),
    };
    view! {
        <div class="cond-groups">
            {if empty {
                view! { <p class="muted">{t("Every entry matches. Add conditions to narrow it down.")}</p> }.into_any()
            } else {
                groups.iter().enumerate().map(|(gi, g)| view! {
                    {(gi > 0).then(|| view! { <div class="or-sep">{t("or")}</div> })}
                    <div class="cond-group">
                        {g.iter().enumerate().map(|(ci, c)| view! { <ConditionRow gi=gi ci=ci cond=c.clone() edit=edit edit_s=edit_s /> }).collect_view()}
                        <button class="link" on:click=move |_| edit_s(Box::new(move |d| d.any[gi].push(blank())))>{t("+ and…")}</button>
                    </div>
                }).collect_view().into_any()
            }}
            <button class="link" on:click=move |_| edit_s(Box::new(move |d| d.any.push(vec![blank()])))>
                {if empty { t("+ Add a condition") } else { t("+ or…") }}
            </button>
        </div>
    }
}

#[component]
fn ConditionRow(
    gi: usize,
    ci: usize,
    cond: Condition,
    edit: impl Fn(CondEdit) + Copy + Send + Sync + 'static,
    edit_s: impl Fn(CondEdit) + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let field = cond.field;
    let set = move |f: Box<dyn FnOnce(&mut Condition)>| {
        edit(Box::new(move |d| {
            if let Some(c) = d.any.get_mut(gi).and_then(|g| g.get_mut(ci)) {
                f(c);
            }
        }))
    };
    let set_s = move |f: Box<dyn FnOnce(&mut Condition)>| {
        edit_s(Box::new(move |d| {
            if let Some(c) = d.any.get_mut(gi).and_then(|g| g.get_mut(ci)) {
                f(c);
            }
        }))
    };
    let value_input = match field.kind() {
        FieldKind::View => view! {
            <select aria-label=t("Value") on:change=move |ev| { let v = event_target_value(&ev); set(Box::new(move |c| c.value = v)); }>
                {ViewType::ALL.into_iter().map(|v| view! { <option value=v.as_str() selected=cond.value == v.as_str()>{t(v.label())}</option> }).collect_view()}
            </select>
        }.into_any(),
        FieldKind::Status => view! {
            <select aria-label=t("Value") on:change=move |ev| { let v = event_target_value(&ev); set(Box::new(move |c| c.value = v)); }>
                {[("unread", t("Unread")), ("read", t("Read")), ("starred", t("Starred")), ("unstarred", t("Not starred"))].into_iter()
                    .map(|(v, l)| view! { <option value=v selected=cond.value == v>{l}</option> }).collect_view()}
            </select>
        }.into_any(),
        FieldKind::Number => view! {
            <input type="number" aria-label=t("Value") prop:value=cond.value.clone()
                on:input=move |ev| { let v = event_target_value(&ev); set(Box::new(move |c| c.value = v)); } />
        }.into_any(),
        FieldKind::Text => view! {
            <input type="text" aria-label=t("Value") placeholder=if cond.op == Op::Regex { t("regular expression") } else { t("text") } prop:value=cond.value.clone()
                on:input=move |ev| { let v = event_target_value(&ev); set(Box::new(move |c| c.value = v)); } />
        }.into_any(),
    };
    view! {
        <div class="cond">
            <select aria-label=t("Field") on:change=move |ev| {
                let f = parse_field(&event_target_value(&ev));
                set_s(Box::new(move |c| {
                    c.field = f;
                    c.op = f.ops()[0];
                    c.value = match f.kind() { FieldKind::View => "articles".into(), FieldKind::Status => "unread".into(), _ => String::new() };
                }));
            }>
                {Field::ALL.into_iter().map(|f| view! { <option value=key_of(&f) selected=f == field>{t(f.label())}</option> }).collect_view()}
            </select>
            <select aria-label=t("Operator") on:change=move |ev| { let o = parse_op(&event_target_value(&ev)); set(Box::new(move |c| c.op = o)); }>
                {field.ops().iter().map(|o| view! { <option value=key_of(o) selected=*o == cond.op>{t(o.label())}</option> }).collect_view()}
            </select>
            {value_input}
            <button class="icon-btn small" aria-label=t("Remove condition") title=t("Remove") on:click=move |_| edit_s(Box::new(move |d| {
                if let Some(g) = d.any.get_mut(gi) {
                    if ci < g.len() { g.remove(ci); }
                    if g.is_empty() { d.any.remove(gi); }
                }
            }))><Icon i=I::X size=14 /></button>
        </div>
    }
}

#[component]
fn RewriteRow(
    i: usize,
    rw: Rewrite,
    edit: impl Fn(Edit) + Copy + Send + Sync + 'static,
    edit_s: impl Fn(Edit) + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let set = move |f: Box<dyn FnOnce(&mut Rewrite)>| {
        edit(Box::new(move |d| {
            for o in d.operations.iter_mut() {
                if let Operation::Rewrite { rules } = o
                    && let Some(r) = rules.get_mut(i)
                {
                    f(r);
                    return;
                }
            }
        }))
    };
    view! {
        <div class="cond rewrite">
            <select aria-label=t("Where") on:change=move |ev| {
                let target = match event_target_value(&ev).as_str() { "title" => RewriteTarget::Title, "content" => RewriteTarget::Content, _ => RewriteTarget::All };
                set(Box::new(move |r| r.target = target));
            }>
                <option value="all" selected=rw.target == RewriteTarget::All>{t("Title & body")}</option>
                <option value="title" selected=rw.target == RewriteTarget::Title>{t("Title")}</option>
                <option value="content" selected=rw.target == RewriteTarget::Content>{t("Body")}</option>
            </select>
            <input type="text" aria-label=t("Replace") placeholder=t("replace…") prop:value=rw.from.clone()
                on:input=move |ev| { let v = event_target_value(&ev); set(Box::new(move |r| r.from = v)); } />
            <input type="text" aria-label=t("With") placeholder=t("with (empty removes)") prop:value=rw.to.clone()
                on:input=move |ev| { let v = event_target_value(&ev); set(Box::new(move |r| r.to = v)); } />
            <label class="radio" title=t("Regular expression; use $1 in the replacement")><input type="checkbox" prop:checked=rw.regex
                on:change=move |ev| { let v = event_target_checked(&ev); set(Box::new(move |r| r.regex = v)); } />{t("Regex")}</label>
            <button class="icon-btn small" aria-label=t("Remove replacement") on:click=move |_| edit_s(Box::new(move |d| {
                for o in d.operations.iter_mut() {
                    if let Operation::Rewrite { rules } = o && i < rules.len() { rules.remove(i); }
                }
            }))><Icon i=I::X size=14 /></button>
        </div>
    }
}
