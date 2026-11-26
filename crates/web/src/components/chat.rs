//! The AI chat: a floating or fixed panel, or a full page. Sessions live on
//! the server; answers stream in as `chat_message` events.

use leptos::{html, prelude::*, task::spawn_local};
use lumen_types::*;
use wasm_bindgen::JsCast;

use crate::tf;

use crate::{
    ai::ChatView,
    api,
    i18n::t,
    icons::{I, Icon},
    state::{App, Source, app},
    util::{copy_to_clipboard, open_in_new_tab, relative_time},
};

/// What's on screen, as chat context.
pub fn screen_context(app: App) -> ChatContext {
    let mut c = ChatContext {
        entry_id: app.selected.get_untracked(),
        unread_only: app.unread_only.get_untracked(),
        ..Default::default()
    };
    match app.source.get_untracked() {
        Source::Feed(id) => c.feed_id = Some(id),
        Source::Folder(id) => c.folder_id = Some(id),
        Source::All => c.view = Some(app.view.get_untracked()),
        _ => {}
    }
    c
}

/// The visible timeline as context (for list shortcuts).
pub fn timeline_context(app: App) -> ChatContext {
    let mut c = screen_context(app);
    c.entry_id = None;
    c.entry_ids = app
        .entries
        .with_untracked(|e| e.iter().take(100).map(|x| x.id).collect());
    c
}

fn require_ai(app: App) -> bool {
    if app.ai.ready(AiTask::Chat) {
        return true;
    }
    app.error(t("Add an AI provider in Settings → AI first"));
    app.modal
        .set(crate::state::Modal::Settings(crate::state::SettingsTab::Ai));
    false
}

/// Open the chat. With `send`, start a new chat with `prompt` right away;
/// otherwise put `prompt` in the composer.
pub fn ask(app: App, prompt: String, context: Option<ChatContext>, send: bool) {
    if !require_ai(app) {
        return;
    }
    let ai = app.ai;
    if ai.chat.get_untracked() == ChatView::Closed {
        ai.chat.set(ChatView::Panel);
    }
    if !send {
        ai.forced_context.set(context);
        ai.composer.set(prompt);
        focus_composer();
        return;
    }
    ai.new_session();
    spawn_local(async move {
        let result = async {
            let s = api::create_chat().await?;
            ai.session.set(Some(s.id));
            let input = ChatInput {
                text: prompt,
                context: context.unwrap_or_default(),
                ..Default::default()
            };
            api::send_chat(s.id, &input).await
        }
        .await;
        match result {
            Ok(t) => {
                ai.set_thread(t);
                ai.reload_sessions();
            }
            Err(e) => app.error(e.message),
        }
    });
}

/// Run an AI shortcut on an entry (`Some`) or the visible timeline.
pub fn run_shortcut(app: App, sc: &AiShortcut, entry: Option<i64>) {
    let ctx = match entry {
        Some(id) => ChatContext {
            entry_id: Some(id),
            ..Default::default()
        },
        None => timeline_context(app),
    };
    ask(app, sc.prompt.clone(), Some(ctx), true);
}

pub fn toggle(app: App) {
    let ai = app.ai;
    match ai.chat.get_untracked() {
        ChatView::Closed => {
            if require_ai(app) {
                ai.chat.set(ChatView::Panel);
                ai.reload_sessions();
                focus_composer();
            }
        }
        _ => ai.chat.set(ChatView::Closed),
    }
}

fn focus_composer() {
    request_animation_frame(|| {
        if let Some(el) = document()
            .get_element_by_id("chat-input")
            .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok())
        {
            let _ = el.focus();
        }
    });
}

/// Date ranges offered as @-mentions.
fn ranges() -> Vec<Mention> {
    let day = 86_400_000.0;
    let today = js_sys::Date::new_0();
    today.set_hours(0);
    today.set_minutes(0);
    today.set_seconds(0);
    today.set_milliseconds(0);
    let t0 = today.get_time();
    let month = js_sys::Date::new_0();
    month.set_date(1);
    month.set_hours(0);
    month.set_minutes(0);
    month.set_seconds(0);
    month.set_milliseconds(0);
    let now = js_sys::Date::now() + 1.0;
    let r = |label: &str, from: f64, to: f64| Mention::Range {
        label: label.into(),
        from: from as i64,
        to: to as i64,
    };
    vec![
        r("Today", t0, now),
        r("Yesterday", t0 - day, t0),
        r("Last 7 days", t0 - 6.0 * day, now),
        r("This month", month.get_time(), now),
        r("Last 30 days", t0 - 29.0 * day, now),
    ]
}

fn mention_hint(m: &Mention) -> String {
    match m {
        Mention::Entry { .. } => t("entry"),
        Mention::Feed { .. } => t("feed"),
        Mention::Folder { .. } => t("folder"),
        Mention::View { .. } => t("view"),
        Mention::Range { .. } => t("dates"),
    }
}

fn local_mentions(app: App, q: &str) -> Vec<Mention> {
    let q = q.to_lowercase();
    let mut out: Vec<Mention> = ranges();
    out.extend(ViewType::ALL.into_iter().map(|v| Mention::View { view: v }));
    app.tree.with_untracked(|t| {
        fn walk(nodes: &[FolderNode], out: &mut Vec<Mention>) {
            for n in nodes {
                out.push(Mention::Folder {
                    id: n.folder.id,
                    label: n.folder.name.clone(),
                });
                for f in &n.feeds {
                    out.push(Mention::Feed {
                        id: f.feed.id,
                        label: f.feed.display_title().to_string(),
                    });
                }
                walk(&n.children, out);
            }
        }
        walk(&t.folders, &mut out);
        for f in &t.feeds {
            out.push(Mention::Feed {
                id: f.feed.id,
                label: f.feed.display_title().to_string(),
            });
        }
    });
    out.retain(|m| m.label().to_lowercase().contains(&q));
    out.truncate(12);
    out
}

#[derive(Clone, PartialEq)]
enum Suggestion {
    Mention(Mention),
    Shortcut(AiShortcut),
}

#[component]
pub fn ChatPanel() -> impl IntoView {
    let app = app();
    let ai = app.ai;
    let history = RwSignal::new(false);
    let open = move || ai.chat.get() != ChatView::Closed;
    let launcher = move || {
        ai.chat.get() == ChatView::Closed
            && ai.settings.with(|s| s.show_launcher_button)
            && ai.ready(AiTask::Chat)
    };
    let title = move || {
        let id = ai.session.get();
        ai.sessions
            .with(|s| {
                id.and_then(|id| s.iter().find(|x| x.id == id))
                    .map(|x| x.title.clone())
                    .filter(|t| !t.is_empty())
            })
            .unwrap_or_else(|| t("New chat"))
    };
    view! {
        <Show when=open>
            <aside class="chat" aria-label=t("AI chat")
                class:floating=move || ai.chat.get() == ChatView::Panel && ai.settings.with(|s| s.panel_style == PanelStyle::Floating)
                class:fixed=move || ai.chat.get() == ChatView::Panel && ai.settings.with(|s| s.panel_style == PanelStyle::Fixed)
                class:full=move || ai.chat.get() == ChatView::Full
                style:--chat-w=move || format!("{}px", ai.settings.with(|s| s.panel_width))
                on:dragover=|ev: web_sys::DragEvent| ev.prevent_default()>
                <header class="chat-head">
                    <button class="icon-btn" class:on=move || history.get() title=t("Chats") aria-label=t("Chat history") aria-pressed=move || history.get().to_string()
                        on:click=move |_| { if !history.get_untracked() { ai.reload_sessions(); } history.update(|h| *h = !*h); }>
                        <Icon i=I::History />
                        <Show when=move || ai.has_unread()><span class="dot" aria-label=t("Unread replies")></span></Show>
                    </button>
                    <h2 class="chat-title" title=title>{title}</h2>
                    <button class="icon-btn" title=t("New chat") aria-label=t("New chat") on:click=move |_| { history.set(false); ai.new_session(); focus_composer(); }><Icon i=I::Plus /></button>
                    {move || ai.session.get().map(|id| view! {
                        <a class="icon-btn" href=format!("/api/ai/chats/{id}/export") download="" title=t("Export as Markdown") aria-label=t("Export as Markdown")><Icon i=I::Download /></a>
                    })}
                    <button class="icon-btn" title=move || if ai.chat.get() == ChatView::Full { t("Back to the panel") } else { t("Full page") }
                        aria-label=t("Toggle full page")
                        on:click=move |_| ai.chat.update(|c| *c = if *c == ChatView::Full { ChatView::Panel } else { ChatView::Full })>
                        {move || view! { <Icon i=if ai.chat.get() == ChatView::Full { I::Collapse } else { I::Expand } /> }}
                    </button>
                    <button class="icon-btn" title=t("Close (⌘I)") aria-label=t("Close chat") on:click=move |_| ai.chat.set(ChatView::Closed)><Icon i=I::X /></button>
                </header>
                {move || if history.get() {
                    view! { <History on_pick=Callback::new(move |_| history.set(false)) /> }.into_any()
                } else {
                    view! { <Thread /> }.into_any()
                }}
                <Composer />
            </aside>
        </Show>
        <Show when=launcher>
            <button class="ai-launcher" title=t("Ask AI (⌘I)") aria-label=t("Open AI chat") on:click=move |_| toggle(app)>
                <Icon i=I::Sparkle size=22 />
                <Show when=move || ai.has_unread()><span class="dot"></span></Show>
            </button>
        </Show>
    }
}

#[component]
fn History(on_pick: Callback<()>) -> impl IntoView {
    let app = app();
    let ai = app.ai;
    view! {
        <div class="chat-history" role="list">
            {move || ai.sessions.get().into_iter().map(|s| {
                let id = s.id;
                view! {
                    <div class="chat-session" role="listitem" class:current=move || ai.session.get() == Some(id)>
                        <button class="chat-session-open" on:click=move |_| { ai.open_session(id); on_pick.run(()); }>
                            {s.unread.then(|| view! { <span class="dot" aria-label=t("Unread")></span> })}
                            <span class="chat-session-title">{if s.title.is_empty() { t("New chat") } else { s.title.clone() }}</span>
                            {(s.kind == SessionKind::Task).then(|| view! { <span class="chip">{t("report")}</span> })}
                            <small>{relative_time(s.updated_at)}</small>
                        </button>
                        <button class="icon-btn small" aria-label=t("Delete chat") title=t("Delete") on:click=move |_| {
                            spawn_local(async move {
                                if api::delete_chat(id).await.is_ok() && ai.session.get_untracked() == Some(id) {
                                    ai.new_session();
                                }
                                ai.reload_sessions();
                            });
                        }><Icon i=I::Trash size=14 /></button>
                    </div>
                }
            }).collect_view()}
            <Show when=move || ai.sessions.with(|s| s.is_empty())>
                <p class="muted chat-empty-note">{t("No chats yet.")}</p>
            </Show>
        </div>
    }
}

#[component]
fn Thread() -> impl IntoView {
    let app = app();
    let ai = app.ai;
    let scroller = NodeRef::<html::Div>::new();
    // Follow the answer while it streams.
    Effect::new(move |_| {
        ai.messages.track();
        if !ai.settings.with_untracked(|s| s.autoscroll_streaming) {
            return;
        }
        request_animation_frame(move || {
            if let Some(el) = scroller.get_untracked() {
                el.set_scroll_top(el.scroll_height());
            }
        });
    });
    // Links: entries open in Lumen, the rest in a new tab.
    let on_click = move |ev: web_sys::MouseEvent| {
        let Some(a) = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            .and_then(|t| t.closest("a[href]").ok().flatten())
        else {
            return;
        };
        if a.closest(".chat-head").ok().flatten().is_some() || a.has_attribute("download") {
            return;
        }
        let href = a.get_attribute("href").unwrap_or_default();
        ev.prevent_default();
        if let Some(id) = href
            .strip_prefix("/entry/")
            .and_then(|s| s.trim_end_matches('/').parse::<i64>().ok())
        {
            app.ensure_cached(id);
            app.activate_entry(id);
            if ai.chat.get_untracked() == ChatView::Full {
                ai.chat.set(ChatView::Panel);
            }
        } else if href.starts_with("http") {
            open_in_new_tab(&href);
        }
    };
    view! {
        <div class="chat-thread" node_ref=scroller on:click=on_click aria-live="polite">
            <Show when=move || ai.messages.with(|m| m.is_empty())>
                <Starters />
            </Show>
            <For each=move || ai.messages.get() key=|m| (m.id, m.status as u8, m.parts.len(), m.html.len()) let:m>
                <MessageView m=m />
            </For>
        </div>
    }
}

#[component]
fn Starters() -> impl IntoView {
    let app = app();
    let shortcuts = move || {
        app.ai.settings.with(|s| {
            s.shortcuts
                .iter()
                .filter(|x| x.enabled)
                .cloned()
                .collect::<Vec<_>>()
        })
    };
    view! {
        <div class="chat-starters">
            <p class="chat-hello"><Icon i=I::Sparkle size=18 />{t("Ask about your feeds, an article, or what's new.")}</p>
            <div class="starter-grid">
                <button class="starter" on:click=move |_| ask(app, "Summarize what's new in my unread entries today, grouped by topic.".into(), Some(screen_context(app)), true)>{t("What's new today?")}</button>
                <button class="starter" on:click=move |_| ask(app, "I'd like to find new feeds. Ask me what I'm interested in, then suggest feeds to follow.".into(), None, true)>{t("Find feeds for my interests")}</button>
                {move || app.selected.get().map(|id| view! {
                    <button class="starter" on:click=move |_| ask(app, "Give me the key points of this article and anything worth questioning.".into(), Some(ChatContext { entry_id: Some(id), ..Default::default() }), true)>{t("Explain this article")}</button>
                })}
                {move || shortcuts().into_iter().take(4).map(|sc| {
                    let sc2 = sc.clone();
                    view! {
                        <button class="starter" on:click=move |_| run_shortcut(app, &sc2, if sc2.targets.entry { app.selected.get_untracked() } else { None })>
                            <span aria-hidden="true">{sc.icon.clone()}" "</span>{sc.name.clone()}
                        </button>
                    }
                }).collect_view()}
            </div>
        </div>
    }
}

fn context_label(app: App, c: &ChatContext) -> Vec<String> {
    let mut out = vec![];
    if let Some(id) = c.entry_id {
        let title = app
            .cache
            .with_untracked(|m| m.get(&id).and_then(|e| e.title.clone()))
            .unwrap_or_else(|| t("Entry"));
        out.push(format!("📄 {title}"));
    }
    if !c.entry_ids.is_empty() {
        out.push(tf!("{n} entries", n = c.entry_ids.len()));
    } else if let Some(f) = c.feed_id.and_then(|f| app.feed(f)) {
        out.push(f.display_title().to_string());
    } else if let Some(f) = c.folder_id.and_then(|f| app.folder(f)) {
        out.push(f.name);
    }
    if c.unread_only {
        out.push(t("unread"));
    }
    out.extend(c.mentions.iter().map(|m| format!("@{}", m.label())));
    out
}

#[component]
fn MessageView(m: ChatMessage) -> impl IntoView {
    let app = app();
    let ai = app.ai;
    let id = m.id;
    let text = m
        .parts
        .iter()
        .filter_map(|p| match p {
            ChatPart::Text { text } => Some(text.clone()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    let is_last = move || ai.messages.with(|l| l.last().map(|x| x.id) == Some(id));
    if m.role == ChatRole::User {
        let chips = context_label(app, &m.context);
        let files: Vec<String> = m
            .parts
            .iter()
            .filter_map(|p| match p {
                ChatPart::Attachment { name, .. } => Some(name.clone()),
                _ => None,
            })
            .collect();
        let edit_text = text.clone();
        let copy_text = text.clone();
        return view! {
            <div class="msg user">
                {(!chips.is_empty() || !files.is_empty()).then(|| view! {
                    <div class="msg-chips">
                        {chips.into_iter().map(|c| view! { <span class="chip">{c}</span> }).collect_view()}
                        {files.into_iter().map(|f| view! { <span class="chip"><Icon i=I::Paperclip size=12 />{f}</span> }).collect_view()}
                    </div>
                })}
                <div class="msg-text">{text}</div>
                <div class="msg-actions">
                    <button class="icon-btn small" title=t("Copy") aria-label=t("Copy message") on:click=move |_| { copy_to_clipboard(&copy_text); app.toast(t("Copied")); }><Icon i=I::Link size=13 /></button>
                    <button class="icon-btn small" title=t("Edit and resend") aria-label=t("Edit message") on:click=move |_| {
                        ai.composer.set(edit_text.clone());
                        ai.forced_context.set(None);
                        ai.editing.set(Some(id));
                        focus_composer();
                    }><Icon i=I::Edit size=13 /></button>
                </div>
            </div>
        }
        .into_any();
    }
    let streaming = m.status == MessageStatus::Streaming;
    let tools: Vec<ChatPart> = m
        .parts
        .iter()
        .filter(|p| matches!(p, ChatPart::Tool { .. }))
        .cloned()
        .collect();
    let footer = {
        let mut bits = vec![];
        if let Some(model) = &m.model {
            bits.push(model.clone());
        }
        if let Some(u) = m.usage.filter(|u| u.input_tokens + u.output_tokens > 0) {
            bits.push(tf!(
                "{input} in · {output} out",
                input = u.input_tokens,
                output = u.output_tokens
            ));
        }
        if let Some(d) = m.duration_ms.filter(|_| !streaming) {
            bits.push(tf!(
                "{seconds} s",
                seconds = format!("{:.1}", d as f64 / 1000.0)
            ));
        }
        bits.join(" · ")
    };
    let copy_text = text.clone();
    let error = m.error.clone();
    let status = m.status;
    view! {
        <div class="msg assistant" class:streaming=streaming>
            {(!tools.is_empty()).then(|| view! {
                <div class="msg-tools">
                    {tools.into_iter().map(|part| {
                        let ChatPart::Tool { name, input, output, is_error, .. } = part else { unreachable!() };
                        let running = output.is_none();
                        let label = tool_label(&name);
                        view! {
                            <details class="tool-call" class:error=is_error>
                                <summary><Icon i=I::Bolt size=13 /><span>{label}</span>
                                    <small>{if running { t("running…") } else if is_error { t("failed") } else { t("done") }}</small></summary>
                                <pre class="tool-io">{serde_json::to_string_pretty(&input).unwrap_or_default()}</pre>
                                {output.map(|o| view! { <pre class="tool-io out">{o}</pre> })}
                            </details>
                        }
                    }).collect_view()}
                </div>
            })}
            <div class="msg-body prose" inner_html=m.html></div>
            {(streaming && text.is_empty()).then(|| view! { <div class="typing" aria-label=t("Writing")><span></span><span></span><span></span></div> })}
            {error.map(|e| view! {
                <p class="error msg-error" role="alert">{if e == "interrupted" { t("This answer was interrupted.") } else { e }}
                    <Show when=is_last><button class="link" on:click=move |_| retry(app)>{t("Try again")}</button></Show></p>
            })}
            {(status == MessageStatus::Stopped).then(|| view! { <p class="muted msg-error">{t("Stopped.")} <Show when=is_last><button class="link" on:click=move |_| retry(app)>{t("Regenerate")}</button></Show></p> })}
            {(!streaming).then(|| view! {
                <div class="msg-foot">
                    <span>{footer}</span>
                    <button class="icon-btn small" title=t("Copy") aria-label=t("Copy answer") on:click=move |_| { copy_to_clipboard(&copy_text); app.toast(t("Copied")); }><Icon i=I::Link size=13 /></button>
                    <Show when=move || is_last() && status == MessageStatus::Done>
                        <button class="icon-btn small" title=t("Regenerate") aria-label=t("Regenerate answer") on:click=move |_| retry(app)><Icon i=I::Refresh size=13 /></button>
                    </Show>
                </div>
            })}
        </div>
    }
    .into_any()
}

fn tool_label(name: &str) -> String {
    match name {
        "search_entries" => t("Searched your entries"),
        "get_entry" => t("Read an entry"),
        "list_entries" => t("Listed entries"),
        "list_subscriptions" => t("Looked at your subscriptions"),
        "find_feeds" => t("Looked for feeds"),
        "subscribe" => t("Subscribed"),
        "mark_read" => t("Changed read state"),
        "star" => t("Changed stars"),
        other if other.starts_with("mcp_") => {
            let tool = other.splitn(3, '_').nth(2).unwrap_or(other);
            tf!("Used {tool}", tool = tool)
        }
        other => tf!("Used {tool}", tool = other),
    }
}

fn retry(app: App) {
    let ai = app.ai;
    let Some(id) = ai.session.get_untracked() else {
        return;
    };
    spawn_local(async move {
        match api::retry_chat(id).await {
            Ok(t) => ai.set_thread(t),
            Err(e) => app.error(e.message),
        }
    });
}

#[component]
fn Composer() -> impl IntoView {
    let app = app();
    let ai = app.ai;
    let input = NodeRef::<html::Textarea>::new();
    let with_entry = RwSignal::new(true);
    let with_source = RwSignal::new(true);
    let mentions = RwSignal::new(Vec::<Mention>::new());
    let files = RwSignal::new(Vec::<UploadedFile>::new());
    let uploading = RwSignal::new(0usize);
    let typeahead = RwSignal::new(None::<(char, String)>);
    let entry_hits = RwSignal::new(Vec::<Mention>::new());
    let cursor = RwSignal::new(0usize);
    let search_gen = StoredValue::new(0u32);
    let editing = ai.editing;
    let file_input = NodeRef::<html::Input>::new();

    let suggestions = Memo::new(move |_| -> Vec<Suggestion> {
        match typeahead.get() {
            Some(('/', q)) => {
                let q = q.to_lowercase();
                ai.settings.with(|s| {
                    s.shortcuts
                        .iter()
                        .filter(|x| x.enabled && x.name.to_lowercase().contains(&q))
                        .take(8)
                        .cloned()
                        .map(Suggestion::Shortcut)
                        .collect()
                })
            }
            Some(('@', q)) => {
                let mut v: Vec<Suggestion> = local_mentions(app, &q)
                    .into_iter()
                    .map(Suggestion::Mention)
                    .collect();
                v.extend(entry_hits.get().into_iter().map(Suggestion::Mention));
                v.truncate(14);
                v
            }
            _ => vec![],
        }
    });

    let upload = move |list: web_sys::FileList| {
        for i in 0..list.length() {
            let Some(f) = list.get(i) else { continue };
            uploading.update(|n| *n += 1);
            spawn_local(async move {
                match api::upload_chat_file(&f).await {
                    Ok(u) => files.update(|v| v.push(u)),
                    Err(e) => app.error(format!("{}: {}", f.name(), e.message)),
                }
                uploading.update(|n| *n = n.saturating_sub(1));
            });
        }
    };

    let on_input = move |_| {
        let Some(el) = input.get_untracked() else {
            return;
        };
        let v = el.value();
        ai.composer.set(v.clone());
        let pos = el
            .selection_start()
            .ok()
            .flatten()
            .unwrap_or(v.len() as u32) as usize;
        let before: String = v.chars().take(pos).collect();
        let word = before
            .rsplit(|c: char| c.is_whitespace())
            .next()
            .unwrap_or("")
            .to_string();
        cursor.set(0);
        if before.starts_with('/') && !before.contains(char::is_whitespace) {
            typeahead.set(Some(('/', before[1..].to_string())));
        } else if let Some(q) = word.strip_prefix('@') {
            typeahead.set(Some(('@', q.to_string())));
            let q = q.to_string();
            let g = search_gen.get_value().wrapping_add(1);
            search_gen.set_value(g);
            entry_hits.set(vec![]);
            if q.chars().count() >= 2 {
                set_timeout(
                    move || {
                        if search_gen.get_value() != g {
                            return;
                        }
                        spawn_local(async move {
                            // Any entry can be mentioned, not only the list's.
                            let all = EntryQuery {
                                limit: Some(6),
                                ..Default::default()
                            };
                            if let Ok(hits) = api::search(&q, all).await
                                && search_gen.get_value() == g
                            {
                                entry_hits.set(
                                    hits.into_iter()
                                        .map(|h| Mention::Entry {
                                            id: h.entry.id,
                                            label: h.entry.title.unwrap_or_else(|| t("Untitled")),
                                        })
                                        .collect(),
                                );
                            }
                        });
                    },
                    std::time::Duration::from_millis(250),
                );
            }
        } else {
            typeahead.set(None);
        }
    };

    let pick = move |s: Suggestion| {
        let Some(el) = input.get_untracked() else {
            return;
        };
        let v = el.value();
        match s {
            Suggestion::Shortcut(sc) => {
                ai.composer.set(sc.prompt.clone());
                el.set_value(&sc.prompt);
                if sc.targets.list && !sc.targets.entry {
                    ai.forced_context.set(Some(timeline_context(app)));
                }
            }
            Suggestion::Mention(m) => {
                let pos = el
                    .selection_start()
                    .ok()
                    .flatten()
                    .unwrap_or(v.len() as u32) as usize;
                let before: String = v.chars().take(pos).collect();
                let after: String = v.chars().skip(pos).collect();
                let at = before.rfind('@').unwrap_or(before.len());
                let new = format!("{}@{} {}", &before[..at], m.label(), after);
                el.set_value(&new);
                ai.composer.set(new);
                mentions.update(|list| {
                    if !list.contains(&m) {
                        list.push(m)
                    }
                });
            }
        }
        typeahead.set(None);
        let _ = el.focus();
    };

    let send = move || {
        let text = ai.composer.get_untracked().trim().to_string();
        if (text.is_empty() && files.with_untracked(|f| f.is_empty()))
            || uploading.get_untracked() > 0
        {
            return;
        }
        if !require_ai(app) {
            return;
        }
        let mut context = ai.forced_context.get_untracked().unwrap_or_else(|| {
            let mut c = screen_context(app);
            if !with_entry.get_untracked() {
                c.entry_id = None;
            }
            if !with_source.get_untracked() {
                c.feed_id = None;
                c.folder_id = None;
                c.view = None;
                c.unread_only = false;
            }
            c
        });
        let used: Vec<Mention> = mentions
            .get_untracked()
            .into_iter()
            .filter(|m| text.contains(&format!("@{}", m.label())))
            .collect();
        context.mentions = used;
        let input_body = ChatInput {
            text,
            context,
            attachments: files.get_untracked().into_iter().map(|f| f.id).collect(),
            edit_of: editing.get_untracked(),
        };
        ai.composer.set(String::new());
        ai.forced_context.set(None);
        mentions.set(vec![]);
        files.set(vec![]);
        editing.set(None);
        typeahead.set(None);
        if let Some(el) = input.get_untracked() {
            el.set_value("");
        }
        spawn_local(async move {
            let result = async {
                let id = match ai.session.get_untracked() {
                    Some(id) => id,
                    None => {
                        let s = api::create_chat().await?;
                        ai.session.set(Some(s.id));
                        s.id
                    }
                };
                api::send_chat(id, &input_body).await
            }
            .await;
            match result {
                Ok(t) => {
                    ai.set_thread(t);
                    ai.reload_sessions();
                }
                Err(e) => app.error(e.message),
            }
        });
    };

    let on_key = move |ev: web_sys::KeyboardEvent| {
        let n = suggestions.with_untracked(|s| s.len());
        if typeahead.get_untracked().is_some() && n > 0 {
            match ev.key().as_str() {
                "ArrowDown" => {
                    ev.prevent_default();
                    cursor.update(|c| *c = (*c + 1) % n);
                    return;
                }
                "ArrowUp" => {
                    ev.prevent_default();
                    cursor.update(|c| *c = (*c + n - 1) % n);
                    return;
                }
                "Enter" | "Tab" => {
                    ev.prevent_default();
                    if let Some(s) =
                        suggestions.with_untracked(|s| s.get(cursor.get_untracked()).cloned())
                    {
                        pick(s);
                    }
                    return;
                }
                "Escape" => {
                    ev.prevent_default();
                    ev.stop_propagation();
                    typeahead.set(None);
                    return;
                }
                _ => {}
            }
        }
        if ev.key() == "Enter" && !ev.shift_key() && !ev.is_composing() {
            ev.prevent_default();
            send();
        }
    };

    // Text put in the composer from elsewhere (Ask AI, edit).
    Effect::new(move |_| {
        let v = ai.composer.get();
        if let Some(el) = input.get_untracked()
            && el.value() != v
        {
            el.set_value(&v);
        }
    });

    let entry_chip = move || {
        app.selected.get().map(|id| {
            app.cache
                .with(|m| m.get(&id).and_then(|e| e.title.clone()))
                .unwrap_or_else(|| t("This entry"))
        })
    };
    let source_chip = move || match app.source.get() {
        Source::Feed(id) => app.feed(id).map(|f| f.display_title().to_string()),
        Source::Folder(id) => app.folder(id).map(|f| f.name),
        Source::All => Some(match app.view.get() {
            ViewType::Articles => t("Articles view"),
            ViewType::Social => t("Social view"),
            ViewType::Pictures => t("Pictures view"),
            ViewType::Videos => t("Videos view"),
            ViewType::Audio => t("Audio view"),
            ViewType::Notifications => t("Notifications view"),
        }),
        _ => None,
    };

    view! {
        <form class="chat-composer" on:submit=move |ev| { ev.prevent_default(); send(); }
            on:drop=move |ev: web_sys::DragEvent| {
                ev.prevent_default();
                if let Some(list) = ev.data_transfer().and_then(|d| d.files()) { upload(list); }
            }>
            <div class="composer-chips">
                {move || match ai.forced_context.get() {
                    Some(c) => view! {
                        <span class="chip on">{context_label(app, &c).join(" · ")}
                            <button type="button" class="chip-x" aria-label=t("Remove context") on:click=move |_| ai.forced_context.set(None)>"×"</button></span>
                    }.into_any(),
                    None => view! {
                        {move || entry_chip().map(|label| view! {
                            <button type="button" class="chip" class:on=move || with_entry.get() aria-pressed=move || with_entry.get().to_string()
                                title=t("Include the open entry") on:click=move |_| with_entry.update(|v| *v = !*v)>"📄 "{label}</button>
                        })}
                        {move || source_chip().map(|label| view! {
                            <button type="button" class="chip" class:on=move || with_source.get() aria-pressed=move || with_source.get().to_string()
                                title=t("Include what you're looking at") on:click=move |_| with_source.update(|v| *v = !*v)>{label}
                                {move || app.unread_only.get().then(|| format!(" · {}", t("unread")))}</button>
                        })}
                    }.into_any(),
                }}
                {move || mentions.get().into_iter().map(|m| {
                    let m2 = m.clone();
                    view! { <span class="chip on" title=mention_hint(&m)>"@"{m.label()}
                        <button type="button" class="chip-x" aria-label=t("Remove mention") on:click=move |_| mentions.update(|l| l.retain(|x| *x != m2))>"×"</button></span> }
                }).collect_view()}
                {move || files.get().into_iter().map(|f| {
                    let fid = f.id.clone();
                    view! { <span class="chip on"><Icon i=I::Paperclip size=12 />{f.name.clone()}
                        <button type="button" class="chip-x" aria-label=t("Remove file") on:click=move |_| files.update(|l| l.retain(|x| x.id != fid))>"×"</button></span> }
                }).collect_view()}
                <Show when=move || { uploading.get() > 0 }><span class="chip">{t("Uploading…")}</span></Show>
                <Show when=move || editing.get().is_some()>
                    <span class="chip warn">{t("Editing a message")}<button type="button" class="chip-x" aria-label=t("Cancel editing") on:click=move |_| { editing.set(None); ai.composer.set(String::new()); }>"×"</button></span>
                </Show>
            </div>
            <Show when=move || !suggestions.with(|s| s.is_empty())>
                <ul class="typeahead" role="listbox" aria-label=t("Suggestions")>
                    {move || suggestions.get().into_iter().enumerate().map(|(i, s)| {
                        let (label, hint) = match &s {
                            Suggestion::Shortcut(sc) => (format!("{} {}", sc.icon, sc.name), t("shortcut")),
                            Suggestion::Mention(m) => (m.label(), mention_hint(m)),
                        };
                        let s2 = s.clone();
                        view! {
                            <li role="option" class:active=move || cursor.get() == i aria-selected=move || (cursor.get() == i).to_string()
                                on:mousedown=move |ev| { ev.prevent_default(); pick(s2.clone()); }>
                                <span>{label}</span><small>{hint}</small>
                            </li>
                        }
                    }).collect_view()}
                </ul>
            </Show>
            <div class="composer-row">
                <button type="button" class="icon-btn" title=t("Attach images, PDFs or text") aria-label=t("Attach files")
                    on:click=move |_| if let Some(i) = file_input.get_untracked() { i.click(); }><Icon i=I::Paperclip /></button>
                <input type="file" node_ref=file_input multiple accept="image/*,application/pdf,text/*,.md,.json,.csv" hidden
                    on:change=move |ev| {
                        if let Some(list) = event_target::<web_sys::HtmlInputElement>(&ev).files() { upload(list); }
                        if let Some(i) = file_input.get_untracked() { i.set_value(""); }
                    } />
                <textarea id="chat-input" node_ref=input rows="1" placeholder=t("Ask anything · @ to mention · / for shortcuts")
                    aria-label=t("Message") on:input=on_input on:keydown=on_key
                    on:blur=move |_| set_timeout(move || {
                        // Keep the list if the box has focus again by now.
                        let focused = input.get_untracked().is_some_and(|el| {
                            document().active_element().is_some_and(|a| a.id() == el.id())
                        });
                        if !focused { typeahead.set(None); }
                    }, std::time::Duration::from_millis(150))></textarea>
                {move || if ai.streaming() {
                    view! {
                        <button type="button" class="icon-btn send" title=t("Stop") aria-label=t("Stop the answer")
                            on:click=move |_| if let Some(id) = ai.session.get_untracked() { spawn_local(async move { let _ = api::stop_chat(id).await; }); }>
                            <Icon i=I::Stop />
                        </button>
                    }.into_any()
                } else {
                    view! { <button type="submit" class="icon-btn send" title=t("Send (Enter)") aria-label=t("Send")><Icon i=I::Send /></button> }.into_any()
                }}
            </div>
        </form>
    }
}
