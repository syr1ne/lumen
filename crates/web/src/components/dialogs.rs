//! Edit-feed, edit-folder and "Move to…" dialogs.

use leptos::{prelude::*, task::spawn_local};
use lumen_types::*;

use crate::{
    api,
    components::overlays::ModalShell,
    icons::{I, Icon},
    state::{Modal, TreeKey, app, folder_options, is_within},
    util::{full_date, relative_time},
};

/// "Inherit / On / Off" select for `Option<bool>` settings.
#[component]
fn TriState(
    label: &'static str,
    hint: &'static str,
    value: RwSignal<Option<bool>>,
) -> impl IntoView {
    view! {
        <label class="setting">
            <span class="setting-text"><span>{label}</span><small>{hint}</small></span>
            <select on:change=move |ev| value.set(match event_target_value(&ev).as_str() { "on" => Some(true), "off" => Some(false), _ => None })>
                <option value="" selected=move || value.get().is_none()>"Inherit"</option>
                <option value="on" selected=move || value.get() == Some(true)>"On"</option>
                <option value="off" selected=move || value.get() == Some(false)>"Off"</option>
            </select>
        </label>
    }
}

#[component]
fn FolderSelect(
    value: RwSignal<Option<i64>>,
    #[prop(optional)] exclude: Option<i64>,
) -> impl IntoView {
    let app = app();
    view! {
        <select on:change=move |ev| value.set(event_target_value(&ev).parse().ok())>
            <option value="" selected=move || value.get().is_none()>"Top level"</option>
            {move || app.tree.with(|t| {
                folder_options(t).into_iter()
                    .filter(|(id, _, _)| exclude.is_none_or(|ex| !is_within(t, ex, *id)))
                    .map(|(id, name, depth)| view! {
                        <option value=id.to_string() selected=move || value.get() == Some(id)>{format!("{}{}", "\u{2003}".repeat(depth), name)}</option>
                    }).collect_view()
            })}
        </select>
    }
}

#[component]
pub fn EditFeed(id: i64) -> impl IntoView {
    let app = app();
    let Some(feed) = app.feed(id) else {
        return view! { <ModalShell title="Edit feed"><p class="modal-body muted">"This feed no longer exists."</p></ModalShell> }.into_any();
    };
    let title = RwSignal::new(feed.custom_title.clone().unwrap_or_default());
    let folder = RwSignal::new(feed.folder_id);
    let view_type = RwSignal::new(feed.view_type);
    let interval = RwSignal::new(
        feed.refresh_interval_override
            .map(|s| (s / 60).to_string())
            .unwrap_or_default(),
    );
    let paused = RwSignal::new(feed.paused);
    let full_text = RwSignal::new(feed.settings.full_text);
    let hide = RwSignal::new(feed.settings.hide_from_timeline);
    let mute = RwSignal::new(feed.settings.mute_notifications);
    let busy = RwSignal::new(false);
    let original = feed.clone();

    let save = move |_| {
        let mins = interval
            .get_untracked()
            .trim()
            .parse::<i64>()
            .ok()
            .filter(|m| *m > 0);
        let mut settings = original.settings.clone();
        settings.full_text = full_text.get_untracked();
        settings.hide_from_timeline = hide.get_untracked();
        settings.mute_notifications = mute.get_untracked();
        let t = title.get_untracked().trim().to_string();
        let patch = FeedPatch {
            custom_title: Some((!t.is_empty()).then_some(t)),
            folder_id: Some(folder.get_untracked()),
            view_type: Some(view_type.get_untracked()),
            refresh_interval_override: Some(mins.map(|m| m * 60)),
            paused: Some(paused.get_untracked()),
            settings: Some(settings),
            ..Default::default()
        };
        busy.set(true);
        spawn_local(async move {
            match api::update_feed(id, &patch).await {
                Ok(_) => {
                    app.modal.set(Modal::None);
                    app.reload_tree();
                    app.reload_entries();
                    app.toast("Feed updated");
                }
                Err(e) => {
                    busy.set(false);
                    app.error(e.message);
                }
            }
        });
    };

    view! {
        <ModalShell title="Edit feed">
            <div class="modal-body">
                <div class="feed-facts">
                    <strong>{feed.title.clone().unwrap_or_else(|| feed.url.clone())}</strong>
                    <a class="muted small" href=feed.url.clone() target="_blank" rel="noopener noreferrer">{feed.url.clone()}</a>
                    <span class="muted small">{feed.last_checked_at.map(|t| format!("Checked {} ago", relative_time(t))).unwrap_or_else(|| "Not checked yet".into())}
                        {feed.previous_url.clone().map(|u| format!(" · moved from {u}"))}</span>
                    {feed.last_error.clone().filter(|_| feed.error_count > 0).map(|e| view! {
                        <span class="error small">{format!("Failing{}: {e}", feed.error_since.map(|t| format!(" since {}", full_date(t))).unwrap_or_default())}</span>
                    })}
                </div>
                <div class="form-grid">
                    <label>"Name"<input type="text" placeholder=feed.title.clone().unwrap_or_default() prop:value=move || title.get() on:input=move |ev| title.set(event_target_value(&ev)) /></label>
                    <label>"Folder"<FolderSelect value=folder /></label>
                    <label>"View"
                        <select on:change=move |ev| view_type.set(ViewType::from_i64(event_target_value(&ev).parse().unwrap_or(0)))>
                            {ViewType::ALL.into_iter().map(|v| view! { <option value=v.as_i64().to_string() selected=move || view_type.get() == v>{v.label()}</option> }).collect_view()}
                        </select>
                    </label>
                </div>
                <label class="setting">
                    <span class="setting-text"><span>"Refresh every"</span><small>"Minutes. Leave empty for automatic (or the folder's setting)."</small></span>
                    <input type="number" min="1" placeholder="auto" prop:value=move || interval.get() on:input=move |ev| interval.set(event_target_value(&ev)) />
                </label>
                <TriState label="Fetch full text" hint="Extract the whole article from the website for new entries." value=full_text />
                <label class="setting"><span class="setting-text"><span>"Hide from the All timeline"</span><small>"Still shown when you open this feed."</small></span>
                    <input type="checkbox" class="switch" prop:checked=move || hide.get() on:change=move |ev| hide.set(event_target_checked(&ev)) /></label>
                <label class="setting"><span class="setting-text"><span>"Mute notifications"</span></span>
                    <input type="checkbox" class="switch" prop:checked=move || mute.get() on:change=move |ev| mute.set(event_target_checked(&ev)) /></label>
                <label class="setting"><span class="setting-text"><span>"Pause refreshing"</span></span>
                    <input type="checkbox" class="switch" prop:checked=move || paused.get() on:change=move |ev| paused.set(event_target_checked(&ev)) /></label>
                <div class="form-actions spread">
                    <div class="row-buttons">
                        <button class="button" on:click=move |_| app.refetch(id)><Icon i=I::Refresh size=15 />"Re-fetch"</button>
                        <button class="button danger" on:click=move |_| { app.modal.set(Modal::None); app.unsubscribe(id); }>"Unsubscribe"</button>
                    </div>
                    <button class="button primary" disabled=move || busy.get() on:click=save>"Save"</button>
                </div>
            </div>
        </ModalShell>
    }.into_any()
}

const COLORS: &[&str] = &[
    "#0b7560", "#2f6fdb", "#7c4dce", "#c2410c", "#b42318", "#a8670d", "#4f7a28", "#6f6a61",
];

#[component]
pub fn EditFolder(id: i64) -> impl IntoView {
    let app = app();
    let Some(folder) = app.folder(id) else {
        return view! { <ModalShell title="Edit folder"><p class="modal-body muted">"This folder no longer exists."</p></ModalShell> }.into_any();
    };
    let name = RwSignal::new(folder.name.clone());
    let icon = RwSignal::new(folder.icon.clone().unwrap_or_default());
    let color = RwSignal::new(folder.color.clone());
    let parent = RwSignal::new(folder.parent_id);
    let default_view = RwSignal::new(folder.default_view);
    let sort = RwSignal::new(folder.settings.sort);
    let interval = RwSignal::new(
        folder
            .settings
            .refresh_interval_secs
            .map(|s| (s / 60).to_string())
            .unwrap_or_default(),
    );
    let full_text = RwSignal::new(folder.settings.full_text);
    let hide = RwSignal::new(folder.settings.hide_from_timeline);
    let masonry = RwSignal::new(folder.settings.pictures_masonry);
    let busy = RwSignal::new(false);
    let base = folder.settings.clone();

    let save = move |_| {
        let mut settings = base.clone();
        settings.sort = sort.get_untracked();
        settings.refresh_interval_secs = interval
            .get_untracked()
            .trim()
            .parse::<i64>()
            .ok()
            .filter(|m| *m > 0)
            .map(|m| m * 60);
        settings.full_text = full_text.get_untracked();
        settings.hide_from_timeline = hide.get_untracked();
        settings.pictures_masonry = masonry.get_untracked();
        let icon_v = icon.get_untracked().trim().to_string();
        let patch = FolderPatch {
            name: Some(name.get_untracked()),
            icon: Some((!icon_v.is_empty()).then_some(icon_v)),
            color: Some(color.get_untracked()),
            parent_id: (parent.get_untracked() != folder.parent_id).then(|| parent.get_untracked()),
            default_view: Some(default_view.get_untracked()),
            settings: Some(settings),
            ..Default::default()
        };
        busy.set(true);
        spawn_local(async move {
            match api::update_folder(id, &patch).await {
                Ok(_) => {
                    app.modal.set(Modal::None);
                    app.reload_tree();
                    app.reload_entries();
                    app.toast("Folder updated");
                }
                Err(e) => {
                    busy.set(false);
                    app.error(e.message);
                }
            }
        });
    };

    view! {
        <ModalShell title="Edit folder">
            <div class="modal-body">
                <div class="form-grid">
                    <label>"Name"<input type="text" prop:value=move || name.get() on:input=move |ev| name.set(event_target_value(&ev)) /></label>
                    <label>"Icon"<input type="text" maxlength="4" placeholder="Emoji, e.g. 🦀" prop:value=move || icon.get() on:input=move |ev| icon.set(event_target_value(&ev)) /></label>
                    <label>"Inside"<FolderSelect value=parent exclude=id /></label>
                </div>
                <div class="setting">
                    <span class="setting-text"><span>"Colour"</span></span>
                    <div class="swatches" role="radiogroup" aria-label="Folder colour">
                        <button class="swatch none" role="radio" aria-checked=move || color.get().is_none().to_string() aria-label="No colour"
                            on:click=move |_| color.set(None)></button>
                        {COLORS.iter().map(|c| {
                            let c = c.to_string();
                            let c2 = c.clone();
                            let c3 = c.clone();
                            view! {
                                <button class="swatch" role="radio" style:background=c.clone()
                                    aria-checked=move || (color.get().as_deref() == Some(c2.as_str())).to_string()
                                    aria-label=format!("Colour {c}") on:click=move |_| color.set(Some(c3.clone()))></button>
                            }
                        }).collect_view()}
                    </div>
                </div>
                <h4 class="subhead">"For everything inside (sub-folders inherit)"</h4>
                <label class="setting">
                    <span class="setting-text"><span>"Default view for new feeds"</span></span>
                    <select on:change=move |ev| default_view.set(event_target_value(&ev).parse::<i64>().ok().map(ViewType::from_i64))>
                        <option value="" selected=move || default_view.get().is_none()>"Guess from the feed"</option>
                        {ViewType::ALL.into_iter().map(|v| view! { <option value=v.as_i64().to_string() selected=move || default_view.get() == Some(v)>{v.label()}</option> }).collect_view()}
                    </select>
                </label>
                <label class="setting">
                    <span class="setting-text"><span>"Sort order"</span></span>
                    <select on:change=move |ev| sort.set(match event_target_value(&ev).as_str() { "newest" => Some(SortOrder::Newest), "oldest" => Some(SortOrder::Oldest), _ => None })>
                        <option value="" selected=move || sort.get().is_none()>"Inherit"</option>
                        <option value="newest" selected=move || sort.get() == Some(SortOrder::Newest)>"Newest first"</option>
                        <option value="oldest" selected=move || sort.get() == Some(SortOrder::Oldest)>"Oldest first"</option>
                    </select>
                </label>
                <label class="setting">
                    <span class="setting-text"><span>"Refresh every"</span><small>"Minutes. Empty inherits."</small></span>
                    <input type="number" min="1" placeholder="inherit" prop:value=move || interval.get() on:input=move |ev| interval.set(event_target_value(&ev)) />
                </label>
                <TriState label="Fetch full text" hint="For new entries in these feeds." value=full_text />
                <TriState label="Hide from the All timeline" hint="Still shown when you open the folder." value=hide />
                <label class="setting">
                    <span class="setting-text"><span>"Pictures layout"</span><small>"How this folder looks in the Pictures view."</small></span>
                    <select on:change=move |ev| masonry.set(match event_target_value(&ev).as_str() { "masonry" => Some(true), "grid" => Some(false), _ => None })>
                        <option value="" selected=move || masonry.get().is_none()>"Inherit"</option>
                        <option value="masonry" selected=move || masonry.get() == Some(true)>"Masonry"</option>
                        <option value="grid" selected=move || masonry.get() == Some(false)>"Square grid"</option>
                    </select>
                </label>
                <div class="form-actions">
                    <button class="button primary" disabled=move || busy.get() on:click=save>"Save"</button>
                </div>
            </div>
        </ModalShell>
    }.into_any()
}

/// Pick a destination folder for `App::move_targets`.
#[component]
pub fn MoveTo() -> impl IntoView {
    let app = app();
    let items = app.move_targets.get_untracked();
    let filter = RwSignal::new(String::new());
    let new_name = RwSignal::new(String::new());
    let moving_folders: Vec<i64> = items
        .iter()
        .filter_map(|k| {
            if let TreeKey::Folder(id) = k {
                Some(*id)
            } else {
                None
            }
        })
        .collect();
    let mf = moving_folders.clone();
    let label = match items.len() {
        1 => match items[0] {
            TreeKey::Feed(id) => app
                .feed(id)
                .map(|f| f.display_title().to_string())
                .unwrap_or_default(),
            TreeKey::Folder(id) => app.folder(id).map(|f| f.name).unwrap_or_default(),
        },
        n => format!("{n} items"),
    };

    let move_to = move |dest: Option<i64>| {
        for k in app.move_targets.get_untracked() {
            match k {
                TreeKey::Feed(id) => app.move_feed(id, dest, None),
                TreeKey::Folder(id) => app.move_folder(id, dest, None),
            }
        }
        app.tree_selection.update(|s| s.clear());
        app.modal.set(Modal::None);
        app.toast("Moved");
    };
    let create_and_move = move |_| {
        let name = new_name.get_untracked().trim().to_string();
        if name.is_empty() {
            return;
        }
        spawn_local(async move {
            match api::create_folder(&NewFolder {
                name,
                ..Default::default()
            })
            .await
            {
                Ok(f) => move_to(Some(f.id)),
                Err(e) => app.error(e.message),
            }
        });
    };

    view! {
        <ModalShell title="Move to…">
            <div class="modal-body">
                <p class="muted small">{format!("Moving {label}")}</p>
                <input class="filter" type="search" placeholder="Find a folder" prop:value=move || filter.get() on:input=move |ev| filter.set(event_target_value(&ev)) />
                <ul class="folder-pick" role="listbox">
                    <li><button class="choice-row" on:click=move |_| move_to(None)><Icon i=I::Layers size=16 />"Top level"</button></li>
                    {move || {
                        let q = filter.get().to_lowercase();
                        app.tree.with(|t| folder_options(t).into_iter()
                            .filter(|(id, name, _)| name.to_lowercase().contains(&q) && !mf.iter().any(|m| is_within(t, *m, *id)))
                            .map(|(id, name, depth)| view! {
                                <li><button class="choice-row" style:padding-left=format!("{}px", 12 + if q.is_empty() { depth * 16 } else { 0 }) on:click=move |_| move_to(Some(id))>
                                    <Icon i=I::Folder size=16 />{name}
                                </button></li>
                            }).collect_view())
                    }}
                </ul>
                <form class="add-input" on:submit=move |ev| { ev.prevent_default(); create_and_move(()); }>
                    <Icon i=I::Plus />
                    <input type="text" placeholder="New folder name" prop:value=move || new_name.get() on:input=move |ev| new_name.set(event_target_value(&ev)) />
                    <button class="button" type="submit" disabled=move || new_name.with(|n| n.trim().is_empty())>"Create and move"</button>
                </form>
            </div>
        </ModalShell>
    }
}
