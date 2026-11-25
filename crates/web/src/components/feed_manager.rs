//! The feed manager: every feed in one table, with filters, sorting and
//! bulk actions (move, change view, refresh interval, pause, refresh,
//! unsubscribe).

use std::collections::{HashMap, HashSet};

use leptos::{prelude::*, task::spawn_local};
use lumen_types::*;
use serde_json::json;

use crate::{
    api,
    components::overlays::ModalShell,
    state::{App, Modal, Source, app, folder_options},
    util::relative_time,
};

#[derive(Debug, Clone, Copy, PartialEq)]
enum SortBy {
    Name,
    Folder,
    View,
    Added,
    PerWeek,
    Latest,
    Status,
}

#[derive(Debug, Clone, PartialEq)]
struct Row {
    feed: Feed,
    unread: i64,
    folder: String,
    stats: Option<FeedStats>,
}

fn rows(app: App, stats: &HashMap<i64, FeedStats>) -> Vec<Row> {
    let paths: HashMap<i64, String> = app
        .tree
        .with_untracked(folder_options)
        .into_iter()
        .map(|(id, _, _)| id)
        .map(|id| {
            let mut names = vec![];
            let mut cur = Some(id);
            while let Some(c) = cur {
                let Some(f) = app.folder(c) else { break };
                names.push(f.name.clone());
                cur = f.parent_id;
                if names.len() > 32 {
                    break;
                }
            }
            names.reverse();
            (id, names.join(" › "))
        })
        .collect();
    let mut out = vec![];
    app.tree.with_untracked(|t| {
        fn walk(nodes: &[FolderNode], out: &mut Vec<(Feed, i64)>) {
            for n in nodes {
                out.extend(n.feeds.iter().map(|f| (f.feed.clone(), f.unread)));
                walk(&n.children, out);
            }
        }
        let mut all: Vec<(Feed, i64)> =
            t.feeds.iter().map(|f| (f.feed.clone(), f.unread)).collect();
        walk(&t.folders, &mut all);
        for (feed, unread) in all {
            out.push(Row {
                folder: feed
                    .folder_id
                    .and_then(|f| paths.get(&f).cloned())
                    .unwrap_or_default(),
                stats: stats.get(&feed.id).cloned(),
                feed,
                unread,
            });
        }
    });
    out
}

const INTERVALS: [(&str, Option<i64>); 8] = [
    ("Automatic", None),
    ("15 minutes", Some(900)),
    ("30 minutes", Some(1800)),
    ("1 hour", Some(3600)),
    ("3 hours", Some(10800)),
    ("6 hours", Some(21600)),
    ("12 hours", Some(43200)),
    ("1 day", Some(86400)),
];

#[component]
pub fn FeedManager() -> impl IntoView {
    let app = app();
    let stats = RwSignal::new(HashMap::<i64, FeedStats>::new());
    let filter = RwSignal::new(String::new());
    let status = RwSignal::new("all".to_string());
    let sort = RwSignal::new((SortBy::Name, true));
    let selected = RwSignal::new(HashSet::<i64>::new());
    let busy = RwSignal::new(false);
    let load = move || {
        spawn_local(async move {
            if let Ok(s) = api::feed_stats().await {
                stats.set(s.into_iter().map(|s| (s.feed_id, s)).collect());
            }
        });
    };
    load();

    let visible = Memo::new(move |_| {
        app.tree.track();
        let q = filter.get().to_lowercase();
        let st = status.get();
        let (by, asc) = sort.get();
        let mut list: Vec<Row> = stats
            .with(|s| rows(app, s))
            .into_iter()
            .filter(|r| {
                q.is_empty()
                    || r.feed.display_title().to_lowercase().contains(&q)
                    || r.feed.url.to_lowercase().contains(&q)
                    || r.folder.to_lowercase().contains(&q)
            })
            .filter(|r| match st.as_str() {
                "failing" => r.feed.error_count > 0,
                "paused" => r.feed.paused,
                "quiet" => r.stats.as_ref().is_none_or(|s| s.per_week < 0.25),
                "rsshub" => r.feed.is_rsshub,
                _ => true,
            })
            .collect();
        list.sort_by(|a, b| {
            let o = match by {
                SortBy::Name => a
                    .feed
                    .display_title()
                    .to_lowercase()
                    .cmp(&b.feed.display_title().to_lowercase()),
                SortBy::Folder => a.folder.cmp(&b.folder),
                SortBy::View => a.feed.view_type.as_i64().cmp(&b.feed.view_type.as_i64()),
                SortBy::Added => a.feed.created_at.cmp(&b.feed.created_at),
                SortBy::PerWeek => a
                    .stats
                    .as_ref()
                    .map(|s| s.per_week)
                    .unwrap_or(0.0)
                    .total_cmp(&b.stats.as_ref().map(|s| s.per_week).unwrap_or(0.0)),
                SortBy::Latest => a
                    .stats
                    .as_ref()
                    .and_then(|s| s.latest_at)
                    .cmp(&b.stats.as_ref().and_then(|s| s.latest_at)),
                SortBy::Status => a.feed.error_count.cmp(&b.feed.error_count),
            };
            if asc { o } else { o.reverse() }
        });
        list
    });

    let bulk = move |op: serde_json::Value, label: &'static str| {
        let ids: Vec<i64> = selected.get_untracked().into_iter().collect();
        if ids.is_empty() {
            return;
        }
        busy.set(true);
        spawn_local(async move {
            busy.set(false);
            match api::bulk_feeds(&ids, op).await {
                Ok(()) => {
                    app.toast(format!(
                        "{label}: {} feed{}",
                        ids.len(),
                        if ids.len() == 1 { "" } else { "s" }
                    ));
                    app.reload_tree();
                    load();
                }
                Err(e) => app.error(e.message),
            }
        });
    };

    let header = move |label: &'static str, by: SortBy| {
        view! {
            <th scope="col" aria-sort=move || match sort.get() { (b, true) if b == by => "ascending", (b, false) if b == by => "descending", _ => "none" }>
                <button class="th-sort" on:click=move |_| sort.update(|(b, asc)| { if *b == by { *asc = !*asc } else { *b = by; *asc = true } })>
                    {label}{move || match sort.get() { (b, true) if b == by => " ↑", (b, false) if b == by => " ↓", _ => "" }}
                </button>
            </th>
        }
    };

    view! {
        <ModalShell title="Feed manager" wide=true>
            <div class="modal-body feed-manager">
                <div class="import-tools">
                    <input class="filter" type="search" placeholder="Filter by name, address or folder" aria-label="Filter feeds"
                        prop:value=move || filter.get() on:input=move |ev| filter.set(event_target_value(&ev)) />
                    <select class="filter fm-status" aria-label="Show" on:change=move |ev| status.set(event_target_value(&ev))>
                        <option value="all">"All feeds"</option>
                        <option value="failing">"Failing"</option>
                        <option value="paused">"Paused"</option>
                        <option value="quiet">"Quiet (under 1 a month)"</option>
                        <option value="rsshub">"RSSHub"</option>
                    </select>
                </div>
                <div class="fm-bulk" class:active=move || selected.with(|s| !s.is_empty())>
                    <span>{move || { let n = selected.with(|s| s.len()); if n == 0 { "Select feeds for bulk actions".to_string() } else { format!("{n} selected") } }}</span>
                    <select aria-label="Move to folder" disabled=move || busy.get() on:change=move |ev| {
                        let v = event_target_value(&ev);
                        if v.is_empty() { return; }
                        let folder: Option<i64> = if v == "root" { None } else { v.parse().ok() };
                        bulk(json!({"op": "move", "folder_id": folder}), "Moved");
                    }>
                        <option value="">"Move to…"</option>
                        <option value="root">"Top level"</option>
                        {move || app.tree.with(folder_options).into_iter().map(|(id, name, depth)| view! {
                            <option value=id.to_string()>{format!("{}{}", "\u{2003}".repeat(depth), name)}</option>
                        }).collect_view()}
                    </select>
                    <select aria-label="Change view" disabled=move || busy.get() on:change=move |ev| {
                        let v = event_target_value(&ev);
                        if v.is_empty() { return; }
                        bulk(json!({"op": "set_view", "view_type": v}), "View changed");
                    }>
                        <option value="">"View…"</option>
                        {ViewType::ALL.into_iter().map(|v| view! { <option value=v.as_str()>{v.label()}</option> }).collect_view()}
                    </select>
                    <select aria-label="Refresh interval" disabled=move || busy.get() on:change=move |ev| {
                        let v = event_target_value(&ev);
                        if v.is_empty() { return; }
                        let secs: Option<i64> = v.parse().ok();
                        bulk(json!({"op": "set_interval", "secs": secs}), "Interval set");
                    }>
                        <option value="">"Refresh every…"</option>
                        {INTERVALS.iter().map(|(l, s)| view! { <option value=s.map(|s| s.to_string()).unwrap_or_else(|| "auto".into())>{*l}</option> }).collect_view()}
                    </select>
                    <button class="button" disabled=move || busy.get() on:click=move |_| bulk(json!({"op": "refresh"}), "Refreshing")>"Refresh"</button>
                    <button class="button" disabled=move || busy.get() on:click=move |_| bulk(json!({"op": "pause", "paused": true}), "Paused")>"Pause"</button>
                    <button class="button" disabled=move || busy.get() on:click=move |_| bulk(json!({"op": "pause", "paused": false}), "Resumed")>"Resume"</button>
                    <button class="button danger" disabled=move || busy.get() on:click=move |_| {
                        let n = selected.with_untracked(|s| s.len());
                        if window().confirm_with_message(&format!("Unsubscribe from {n} feed{}? Starred entries are kept.", if n == 1 { "" } else { "s" })).unwrap_or(false) {
                            bulk(json!({"op": "unsubscribe"}), "Unsubscribed");
                            selected.set(HashSet::new());
                        }
                    }>"Unsubscribe"</button>
                </div>
                <div class="fm-table-wrap">
                    <table class="fm-table">
                        <thead><tr>
                            <th scope="col" class="fm-check"><input type="checkbox" aria-label="Select all shown"
                                prop:checked=move || { let v = visible.get(); !v.is_empty() && selected.with(|s| v.iter().all(|r| s.contains(&r.feed.id))) }
                                on:change=move |ev| {
                                    let on = event_target_checked(&ev);
                                    let ids: Vec<i64> = visible.with_untracked(|v| v.iter().map(|r| r.feed.id).collect());
                                    selected.update(|s| for id in ids { if on { s.insert(id); } else { s.remove(&id); } });
                                } /></th>
                            {header("Feed", SortBy::Name)}
                            {header("Folder", SortBy::Folder)}
                            {header("View", SortBy::View)}
                            {header("Added", SortBy::Added)}
                            {header("Per week", SortBy::PerWeek)}
                            {header("Latest", SortBy::Latest)}
                            {header("Status", SortBy::Status)}
                        </tr></thead>
                        <tbody>
                            <For each=move || visible.get() key=|r| format!("{}-{}-{}-{}-{:?}-{}", r.feed.id, r.feed.paused, r.feed.error_count, r.feed.view_type.as_i64(), r.feed.folder_id, r.feed.display_title()) children=move |r| {
                                let id = r.feed.id;
                                let status = if r.feed.paused {
                                    "Paused".to_string()
                                } else if r.feed.error_count > 0 {
                                    format!("Failing: {}", r.feed.last_error.clone().unwrap_or_default())
                                } else {
                                    r.feed.last_success_at.map(|t| format!("OK · {}", relative_time(t))).unwrap_or_else(|| "Not fetched yet".into())
                                };
                                let failing = r.feed.error_count > 0;
                                view! {
                                    <tr class:selected=move || selected.with(|s| s.contains(&id))>
                                        <td class="fm-check"><input type="checkbox" aria-label=format!("Select {}", r.feed.display_title())
                                            prop:checked=move || selected.with(|s| s.contains(&id))
                                            on:change=move |ev| { let on = event_target_checked(&ev); selected.update(|s| { if on { s.insert(id); } else { s.remove(&id); } }); } /></td>
                                        <td class="fm-name">
                                            <button class="link" on:click=move |_| { app.modal.set(Modal::None); app.select_source(Source::Feed(id)); }>{r.feed.display_title().to_string()}</button>
                                            {r.feed.is_rsshub.then(|| view! { <span class="chip">"RSSHub"</span> })}
                                            <small title=r.feed.url.clone()>{r.feed.url.clone()}</small>
                                        </td>
                                        <td>{r.folder.clone()}</td>
                                        <td>{r.feed.view_type.label()}</td>
                                        <td>{relative_time(r.feed.created_at)}</td>
                                        <td class="num">{r.stats.as_ref().map(|s| if s.per_week >= 10.0 { format!("{:.0}", s.per_week) } else { format!("{:.1}", s.per_week) }).unwrap_or_else(|| "0".into())}</td>
                                        <td>{r.stats.as_ref().and_then(|s| s.latest_at).map(relative_time).unwrap_or_else(|| "—".into())}</td>
                                        <td class="fm-status-cell" class:error=failing title=status.clone()>{status.clone()}</td>
                                    </tr>
                                }
                            } />
                        </tbody>
                    </table>
                </div>
                <p class="muted small-print">{move || format!("{} of {} feeds", visible.with(|v| v.len()), stats.with(|s| rows(app, s).len()))}</p>
            </div>
        </ModalShell>
    }
}
