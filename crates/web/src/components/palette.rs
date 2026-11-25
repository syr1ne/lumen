//! ⌘K command palette: every action, feed and folder, plus full-text search.

use leptos::{html, prelude::*};
use lumen_types::ViewType;

use crate::{
    icons::{I, Icon, view_icon},
    state::{App, Modal, Source, Theme, app, folder_options},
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

fn commands() -> Vec<Item> {
    let mut v = vec![
        item(
            "Add feed…",
            "Subscribe by URL, site or rsshub://",
            I::Plus,
            "⌘N",
            |a| a.modal.set(Modal::AddFeed),
        ),
        item(
            "Import or export OPML…",
            "Move subscriptions in or out",
            I::Upload,
            "",
            |a| a.modal.set(Modal::Data),
        ),
        item("Refresh all feeds", "", I::Refresh, "", |a| {
            a.refresh(None, None)
        }),
        item("Refresh current", "", I::Refresh, "R", |a| {
            a.refresh_current()
        }),
        item(
            "Mark all as read",
            "In the current list",
            I::CheckAll,
            "Shift+A",
            |a| a.mark_all_read(),
        ),
        item("Show unread only", "", I::Circle, "", |a| {
            a.unread_only.set(true);
            a.reload_entries();
        }),
        item("Show all entries", "", I::Layers, "", |a| {
            a.unread_only.set(false);
            a.reload_entries();
        }),
        item("Go to All", "", I::Layers, "G A", |a| {
            a.select_source(Source::All)
        }),
        item("Go to Starred", "", I::Star, "G S", |a| {
            a.select_source(Source::Starred)
        }),
        item("Go to Read later", "", I::Bookmark, "G L", |a| {
            a.select_source(Source::ReadLater)
        }),
        item("Go to History", "", I::History, "G H", |a| {
            a.select_source(Source::History)
        }),
        item("Collapse all folders", "", I::Folder, "Shift+C", |a| {
            a.set_all_collapsed(true)
        }),
        item("Expand all folders", "", I::FolderOpen, "", |a| {
            a.set_all_collapsed(false)
        }),
        item("Theme: light", "", I::Sun, "", |a| {
            a.theme.set(Theme::Light)
        }),
        item("Theme: dark", "", I::Moon, "", |a| a.theme.set(Theme::Dark)),
        item("Theme: match system", "", I::Sun, "", |a| {
            a.theme.set(Theme::System)
        }),
        item("Keyboard shortcuts", "", I::Keyboard, "?", |a| {
            a.modal.set(Modal::Help)
        }),
    ];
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
    let mut all = commands();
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
