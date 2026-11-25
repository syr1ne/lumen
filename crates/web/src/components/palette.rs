//! ⌘K command palette: every action, feed and folder, plus full-text search.

use leptos::{html, prelude::*};
use lumen_types::ViewType;

use crate::{
    icons::{I, Icon, view_icon},
    state::{App, Modal, Source, app, folder_options},
};

#[derive(Clone)]
struct Item {
    label: String,
    hint: String,
    icon: I,
    keys: &'static str,
    run: std::sync::Arc<dyn Fn(App) + Send + Sync>,
}

impl PartialEq for Item {
    fn eq(&self, o: &Self) -> bool {
        self.label == o.label && self.hint == o.hint && self.keys == o.keys
    }
}

fn item(
    label: impl Into<String>,
    hint: impl Into<String>,
    icon: I,
    keys: &'static str,
    run: impl Fn(App) + Send + Sync + 'static,
) -> Item {
    Item {
        label: label.into(),
        hint: hint.into(),
        icon,
        keys,
        run: std::sync::Arc::new(run),
    }
}

fn command_icon(id: &str) -> I {
    match id.split('.').next().unwrap_or("") {
        "entry" | "reader" => I::Article,
        "timeline" => I::Layers,
        "sub" => I::Rss,
        "go" => I::Inbox,
        "view" => I::Layers,
        "layout" | "focus" => I::Layers,
        "theme" => I::Sun,
        _ => I::Keyboard,
    }
}

/// Palette items from the command registry, the views and the settings index.
fn commands(app: App) -> Vec<Item> {
    let mut v: Vec<Item> = crate::commands::COMMANDS
        .iter()
        .filter(|c| c.palette)
        .map(|c| {
            let run = c.run;
            let keys: &'static str = c.keys.split(' ').next().unwrap_or("");
            item(c.title, c.category.label(), command_icon(c.id), keys, run)
        })
        .collect();
    for (i, view) in ViewType::ALL.into_iter().enumerate() {
        let keys: &'static str = ["1", "2", "3", "4", "5", "6"][i];
        v.push(item(
            format!("View: {}", view.label()),
            "",
            view_icon(view),
            keys,
            move |a| a.set_view(view),
        ));
    }
    // Integrations and lists, from the current data.
    for (label, run) in crate::components::integrations::targets(app) {
        v.push(item(
            format!("Save to {label}"),
            "Entry",
            I::Upload,
            "",
            move |a| match a.selected.get_untracked() {
                Some(id) => run(id),
                None => a.toast("Select an entry first"),
            },
        ));
    }
    for l in app.collections.with_untracked(|c| c.lists.clone()) {
        let id = l.id;
        v.push(item(
            format!("Go to list: {}", l.title),
            "Lists",
            I::Layers,
            "",
            move |a| a.select_source(crate::state::Source::List(id)),
        ));
        v.push(item(
            format!("Edit list: {}", l.title),
            "Lists",
            I::Edit,
            "",
            move |a| a.modal.set(crate::state::Modal::EditList(Some(id))),
        ));
        v.push(item(
            format!("Copy list ID: {}", l.title),
            "Lists",
            I::Link,
            "",
            move |a| {
                crate::util::copy_to_clipboard(&id.to_string());
                a.toast("List ID copied");
            },
        ));
        if let (true, Some(slug)) = (l.is_public, l.slug.clone()) {
            let url = crate::components::collections::public_url(&slug);
            let url2 = url.clone();
            v.push(item(
                format!("Copy list URL: {}", l.title),
                "Lists",
                I::Link,
                "",
                move |a| {
                    crate::util::copy_to_clipboard(&url);
                    a.toast("List link copied");
                },
            ));
            v.push(item(
                format!("Open list page: {}", l.title),
                "Lists",
                I::External,
                "",
                move |_| crate::util::open_in_new_tab(&url2),
            ));
        }
    }
    // Feeds, so ⌘K finds subscriptions as well as commands and entries.
    app.tree.with_untracked(|t| {
        fn walk(nodes: &[lumen_types::FolderNode], out: &mut Vec<(i64, String)>) {
            for n in nodes {
                out.extend(
                    n.feeds
                        .iter()
                        .map(|f| (f.feed.id, f.feed.display_title().to_string())),
                );
                walk(&n.children, out);
            }
        }
        let mut feeds: Vec<(i64, String)> = t
            .feeds
            .iter()
            .map(|f| (f.feed.id, f.feed.display_title().to_string()))
            .collect();
        walk(&t.folders, &mut feeds);
        for (id, name) in feeds {
            v.push(item(
                format!("Feed: {name}"),
                "Go to feed",
                I::Rss,
                "",
                move |a| a.select_source(crate::state::Source::Feed(id)),
            ));
        }
    });
    for i in app.collections.with_untracked(|c| c.inboxes.clone()) {
        let id = i.id;
        v.push(item(
            format!("Go to inbox: {}", i.title),
            "Inboxes",
            I::Inbox,
            "",
            move |a| a.select_source(crate::state::Source::Inbox(id)),
        ));
    }
    for (label, tab) in crate::components::settings::SETTINGS_INDEX {
        let tab = *tab;
        v.push(item(
            format!("Settings: {label}"),
            tab.label(),
            I::Keyboard,
            "",
            move |a| a.modal.set(crate::state::Modal::Settings(tab)),
        ));
    }
    v
}

/// Lower is better; `None` if no match. Every query word appearing in the
/// text is a strong match (< 100); otherwise fall back to a subsequence match.
fn score(query: &str, text: &str) -> Option<usize> {
    if query.is_empty() {
        return Some(0);
    }
    let text_l = text.to_lowercase();
    let words: Vec<&str> = query.split_whitespace().collect();
    if words.iter().all(|w| text_l.contains(w)) {
        return Some(text_l.find(words[0]).unwrap_or(0).min(99));
    }
    let mut it = text_l.char_indices();
    let mut gaps = 0;
    let mut last = 0;
    for qc in query.chars().filter(|c| !c.is_whitespace()) {
        let (i, _) = it.by_ref().find(|(_, c)| *c == qc)?;
        gaps += i.saturating_sub(last);
        last = i + 1;
    }
    Some(100 + gaps)
}

#[component]
pub fn Palette() -> impl IntoView {
    let app = app();
    let query = RwSignal::new(String::new());
    let active = RwSignal::new(0usize);
    let input = NodeRef::<html::Input>::new();
    Effect::new(move |_| {
        if let Some(el) = input.get() {
            let _ = el.focus();
        }
    });

    let items = Memo::new(move |_| {
        let q = query.get().trim().to_lowercase();
        let mut list: Vec<(usize, usize)> = vec![]; // (score, index into `all`)
        let all = all_items(app);
        for (i, it) in all.iter().enumerate() {
            if let Some(s) = score(&q, &format!("{} {}", it.label, it.hint)) {
                list.push((s, i));
            }
        }
        list.sort_by_key(|(s, _)| *s);
        let strong_match = list.first().is_some_and(|(s, _)| *s < 100);
        let mut out: Vec<Item> = list
            .into_iter()
            .take(40)
            .map(|(_, i)| all[i].clone())
            .collect();
        if !q.is_empty() {
            let text = query.get().trim().to_string();
            // Full-text search leads unless a command/feed/folder matched well.
            out.insert(
                if strong_match { 1.min(out.len()) } else { 0 },
                item(
                    format!("Search entries for “{text}”"),
                    "Full-text search",
                    I::Search,
                    "/",
                    move |a| a.select_source(Source::Search(text.clone())),
                ),
            );
        }
        out
    });
    Effect::new(move |_| {
        query.track();
        active.set(0);
    });

    let run = move |i: usize| {
        if let Some(it) = items.with_untracked(|l| l.get(i).cloned()) {
            app.modal.set(Modal::None);
            (it.run)(app);
        }
    };

    view! {
        <div class="modal-backdrop palette-backdrop" on:click=move |ev| if ev.target() == ev.current_target() { app.modal.set(Modal::None) }>
            <div class="palette" role="dialog" aria-modal="true" aria-label="Command palette">
                <div class="palette-input">
                    <Icon i=I::Search />
                    <input node_ref=input placeholder="Type a command, feed or folder…" aria-label="Command"
                        role="combobox" aria-expanded="true" aria-controls="palette-list"
                        prop:value=move || query.get()
                        on:input=move |ev| query.set(event_target_value(&ev))
                        on:keydown=move |ev| match ev.key().as_str() {
                            "ArrowDown" => { ev.prevent_default(); let n = items.with_untracked(|l| l.len()); if n > 0 { active.update(|a| *a = (*a + 1) % n); } }
                            "ArrowUp" => { ev.prevent_default(); let n = items.with_untracked(|l| l.len()); if n > 0 { active.update(|a| *a = (*a + n - 1) % n); } }
                            "Enter" => { ev.prevent_default(); run(active.get_untracked()); }
                            "Escape" => app.modal.set(Modal::None),
                            _ => {}
                        } />
                </div>
                <ul class="palette-list" id="palette-list" role="listbox">
                    {move || items.get().into_iter().enumerate().map(|(i, it)| view! {
                        <li role="option" class="palette-item" class:active=move || active.get() == i
                            aria-selected=move || (active.get() == i).to_string()
                            on:mouseenter=move |_| active.set(i)
                            on:click=move |_| run(i)>
                            <Icon i=it.icon size=16 />
                            <span class="label">{it.label.clone()}</span>
                            <span class="hint">{it.hint.clone()}</span>
                            {(!it.keys.is_empty()).then(|| view! { <span class="keys">{it.keys.split(' ').map(|k| view! { <kbd>{k}</kbd> }).collect_view()}</span> })}
                        </li>
                    }).collect_view()}
                </ul>
            </div>
        </div>
    }
}

fn all_items(app: App) -> Vec<Item> {
    let mut all = commands(app);
    let (folders, feeds) = app.tree.with(|t| {
        let folders = folder_options(t);
        let mut feeds = vec![];
        fn walk(n: &[lumen_types::FolderNode], out: &mut Vec<lumen_types::Feed>) {
            for x in n {
                out.extend(x.feeds.iter().map(|f| f.feed.clone()));
                walk(&x.children, out);
            }
        }
        walk(&t.folders, &mut feeds);
        feeds.extend(t.feeds.iter().map(|f| f.feed.clone()));
        (folders, feeds)
    });
    for (id, name, _) in folders {
        all.push(item(name, "Folder", I::Folder, "", move |a| {
            a.select_source(Source::Folder(id))
        }));
    }
    for f in feeds {
        let (id, view) = (f.id, f.view_type);
        all.push(item(
            f.display_title().to_string(),
            format!("Feed · {}", view.label()),
            view_icon(view),
            "",
            move |a| {
                if a.view.get_untracked() != view {
                    a.view.set(view);
                }
                a.select_source(Source::Feed(id));
            },
        ));
    }
    all
}

#[cfg(test)]
mod tests {
    use super::score;

    #[test]
    fn fuzzy_scores() {
        assert_eq!(score("", "anything"), Some(0));
        assert_eq!(score("star", "Go to Starred"), Some(6));
        assert_eq!(score("theme light", "Theme: light"), Some(0));
        assert!(score("gtsr", "Go to Starred").unwrap() >= 100);
        assert_eq!(score("zzz", "Go to Starred"), None);
    }
}
