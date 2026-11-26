use lumen_db::{
    Db, DbError, NewEntry, Playback,
    entries::{EntryQuery, EntryStatePatch, Filter, MarkReadRequest, Scope, SearchScope},
    feeds::NewFeed,
    folders::{DeleteMode, FolderPatch, NewFolder},
    settings::{FetchSettings, UiSettings},
};

async fn db() -> (Db, i64) {
    let db = Db::open_in_memory().await.unwrap();
    let user = db
        .create_user("test@example.com", "Test", "x", true)
        .await
        .unwrap();
    (db, user.id)
}

async fn folder(db: &Db, uid: i64, name: &str, parent: Option<i64>) -> i64 {
    db.create_folder(
        uid,
        NewFolder {
            name: name.into(),
            parent_id: parent,
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .id
}

async fn feed(db: &Db, uid: i64, url: &str, folder: Option<i64>) -> i64 {
    db.insert_feed(NewFeed {
        user_id: uid,
        url: url.into(),
        folder_id: folder,
        ..Default::default()
    })
    .await
    .unwrap()
    .id
}

fn entries(n: usize, prefix: &str) -> Vec<NewEntry> {
    (0..n)
        .map(|i| NewEntry {
            guid: format!("{prefix}-{i}"),
            url: Some(format!("https://example.com/{prefix}/{i}")),
            title: Some(format!("{prefix} entry {i}")),
            description: Some(format!("about {prefix} number {i}")),
            published_at: Some(1_700_000_000_000 + i as i64 * 1000),
            ..Default::default()
        })
        .collect()
}

#[tokio::test]
async fn nested_folders_roll_up_unread_counts() {
    let (db, uid) = db().await;
    let tech = folder(&db, uid, "Tech", None).await;
    let rust = folder(&db, uid, "Rust", Some(tech)).await;
    let wasm = folder(&db, uid, "WASM", Some(rust)).await;
    let f1 = feed(&db, uid, "https://a.test/feed", Some(wasm)).await;
    let f2 = feed(&db, uid, "https://b.test/feed", Some(tech)).await;
    let f3 = feed(&db, uid, "https://c.test/feed", None).await;
    db.insert_feed_entries(f1, &entries(3, "a")).await.unwrap();
    db.insert_feed_entries(f2, &entries(2, "b")).await.unwrap();
    db.insert_feed_entries(f3, &entries(4, "c")).await.unwrap();

    let tree = db.tree(uid).await.unwrap();
    assert_eq!(tree.total_unread, 9);
    assert_eq!(tree.feeds.len(), 1);
    let tech_node = &tree.folders[0];
    assert_eq!(tech_node.unread, 5);
    assert_eq!(tech_node.children[0].unread, 3); // Rust
    assert_eq!(tech_node.children[0].children[0].unread, 3); // WASM

    // Marking the Tech folder read is recursive.
    let ids = db
        .mark_scope_read(
            uid,
            &MarkReadRequest {
                scope: Scope::Folder(tech),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(ids.len(), 5);
    let tree = db.tree(uid).await.unwrap();
    assert_eq!(tree.folders[0].unread, 0);
    assert_eq!(tree.total_unread, 4);

    // Undo.
    db.set_entry_state(
        uid,
        &EntryStatePatch {
            ids,
            read: Some(false),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(db.tree(uid).await.unwrap().total_unread, 9);
}

#[tokio::test]
async fn reparenting_prevents_cycles() {
    let (db, uid) = db().await;
    let a = folder(&db, uid, "A", None).await;
    let b = folder(&db, uid, "B", Some(a)).await;
    let c = folder(&db, uid, "C", Some(b)).await;

    for target in [a, b, c] {
        let err = db
            .update_folder(
                a,
                FolderPatch {
                    parent_id: Some(Some(target)),
                    ..Default::default()
                },
            )
            .await
            .unwrap_err();
        assert!(
            matches!(err, DbError::Invalid(_)),
            "moving A under {target} must fail"
        );
    }
    // Moving C to the root, then A under C, is fine.
    db.update_folder(
        c,
        FolderPatch {
            parent_id: Some(None),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let moved = db
        .update_folder(
            a,
            FolderPatch {
                parent_id: Some(Some(c)),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(moved.parent_id, Some(c));
    assert_eq!(db.folder_subtree_ids(c).await.unwrap().len(), 3);
}

#[tokio::test]
async fn delete_folder_modes() {
    let (db, uid) = db().await;
    let root = folder(&db, uid, "Root", None).await;
    let mid = folder(&db, uid, "Mid", Some(root)).await;
    let leaf = folder(&db, uid, "Leaf", Some(mid)).await;
    let f_mid = feed(&db, uid, "https://mid.test/feed", Some(mid)).await;
    let f_leaf = feed(&db, uid, "https://leaf.test/feed", Some(leaf)).await;

    db.delete_folder(mid, DeleteMode::MoveChildrenUp)
        .await
        .unwrap();
    assert_eq!(db.folder(leaf).await.unwrap().parent_id, Some(root));
    assert_eq!(db.feed(f_mid).await.unwrap().folder_id, Some(root));

    db.delete_folder(root, DeleteMode::DeleteFeeds)
        .await
        .unwrap();
    assert!(matches!(db.feed(f_leaf).await, Err(DbError::NotFound)));
    assert!(matches!(db.feed(f_mid).await, Err(DbError::NotFound)));
    assert!(db.folders(uid).await.unwrap().is_empty());
}

#[tokio::test]
async fn entries_dedupe_by_guid_and_hash() {
    let (db, uid) = db().await;
    let f = feed(&db, uid, "https://d.test/feed", None).await;
    let batch = entries(5, "d");
    assert_eq!(
        db.insert_feed_entries(f, &batch)
            .await
            .unwrap()
            .inserted
            .len(),
        5
    );
    // Same batch again: nothing new.
    assert_eq!(
        db.insert_feed_entries(f, &batch)
            .await
            .unwrap()
            .inserted
            .len(),
        0
    );
    // Different GUID, same URL+title: still a duplicate.
    let mut dup = batch[0].clone();
    dup.guid = "changed-guid".into();
    assert_eq!(
        db.insert_feed_entries(f, &[dup])
            .await
            .unwrap()
            .inserted
            .len(),
        0
    );
    // Same GUID with a new title updates in place and keeps state.
    let id = db
        .list_entries(uid, &EntryQuery::default())
        .await
        .unwrap()
        .entries[4]
        .id;
    db.set_entry_state(
        uid,
        &EntryStatePatch {
            ids: vec![id],
            starred: Some(true),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let mut edited = batch[0].clone();
    edited.title = Some("Edited".into());
    let out = db.insert_feed_entries(f, &[edited]).await.unwrap();
    assert_eq!((out.inserted.len(), out.updated), (0, 1));
    let e = db.entry(id).await.unwrap();
    assert_eq!(e.title.as_deref(), Some("Edited"));
    assert!(e.starred_at.is_some());
}

#[tokio::test]
async fn keyset_pagination_and_filters() {
    let (db, uid) = db().await;
    let f = feed(&db, uid, "https://p.test/feed", None).await;
    db.insert_feed_entries(f, &entries(120, "p")).await.unwrap();

    let mut seen = vec![];
    let mut cursor = None;
    loop {
        let page = db
            .list_entries(
                uid,
                &EntryQuery {
                    cursor: cursor.clone(),
                    limit: Some(50),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        seen.extend(page.entries.iter().map(|e| e.published_at.unwrap()));
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(seen.len(), 120);
    assert!(
        seen.windows(2).all(|w| w[0] > w[1]),
        "newest first, no duplicates"
    );

    let first3: Vec<i64> = db
        .list_entries(
            uid,
            &EntryQuery {
                limit: Some(3),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .entries
        .iter()
        .map(|e| e.id)
        .collect();
    db.set_entry_state(
        uid,
        &EntryStatePatch {
            ids: first3.clone(),
            read: Some(true),
            starred: Some(true),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let unread = db
        .list_entries(
            uid,
            &EntryQuery {
                filter: Filter::Unread,
                limit: Some(500),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(unread.entries.len(), 117);
    let starred = db
        .list_entries(
            uid,
            &EntryQuery {
                filter: Filter::Starred,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(starred.entries.len(), 3);
}

#[tokio::test]
async fn full_text_search_is_injection_safe() {
    let (db, uid) = db().await;
    let f = feed(&db, uid, "https://s.test/feed", None).await;
    db.insert_feed_entries(
        f,
        &[NewEntry {
            guid: "1".into(),
            title: Some("Ferris the crab learns async".into()),
            description: Some("Tokio and futures explained".into()),
            ..Default::default()
        }],
    )
    .await
    .unwrap();
    let hits = db
        .search_entries(uid, "ferr", &SearchScope::Library, 10)
        .await
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert!(hits[0].snippet.contains("<mark>"));
    // FTS operators in user input must not error.
    for q in ["\"", "NEAR(", "a OR", "*", "title:x", "-tokio", "(("] {
        db.search_entries(uid, q, &SearchScope::Library, 10)
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn search_stays_within_its_scope() {
    let (db, uid) = db().await;
    let tech = folder(&db, uid, "Tech", None).await;
    let rust = folder(&db, uid, "Rust", Some(tech)).await;
    let a = feed(&db, uid, "https://a.test/feed", Some(rust)).await;
    let b = feed(&db, uid, "https://b.test/feed", None).await;
    db.insert_feed_entries(a, &entries(3, "alpha"))
        .await
        .unwrap();
    db.insert_feed_entries(b, &entries(2, "beta"))
        .await
        .unwrap();
    // Another user's matching entries never show up.
    let other = db
        .create_user("o@example.com", "O", "x", false)
        .await
        .unwrap();
    let c = feed(&db, other.id, "https://c.test/feed", None).await;
    db.insert_feed_entries(c, &entries(4, "gamma"))
        .await
        .unwrap();

    let search = |scope: SearchScope| {
        let db = db.clone();
        async move {
            let mut titles: Vec<String> = db
                .search_entries(uid, "entry", &scope, 50)
                .await
                .unwrap()
                .into_iter()
                .filter_map(|h| h.entry.title)
                .collect();
            titles.sort();
            titles
        }
    };
    let listing = |q: EntryQuery| SearchScope::Listing(q);
    assert_eq!(search(SearchScope::Library).await.len(), 5);
    let in_b = search(listing(EntryQuery {
        feed_id: Some(b),
        ..Default::default()
    }))
    .await;
    assert_eq!(in_b, ["beta entry 0", "beta entry 1"]);
    // A folder covers its sub-folders.
    let in_tech = search(listing(EntryQuery {
        folder_id: Some(tech),
        ..Default::default()
    }))
    .await;
    assert_eq!(in_tech.len(), 3);
    assert!(in_tech.iter().all(|t| t.starts_with("alpha")));

    // Starred covers only starred entries, wherever they come from.
    let beta: Vec<i64> = db
        .list_entries(
            uid,
            &EntryQuery {
                feed_id: Some(b),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .entries
        .iter()
        .map(|e| e.id)
        .collect();
    db.set_entry_state(
        uid,
        &EntryStatePatch {
            ids: vec![beta[0]],
            starred: Some(true),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let starred = search(listing(EntryQuery {
        filter: Filter::Starred,
        ..Default::default()
    }))
    .await;
    assert_eq!(starred.len(), 1);
    assert!(starred[0].starts_with("beta"));

    // An explicit set of entries, and an empty one.
    assert_eq!(search(SearchScope::Among(beta.clone())).await.len(), 2);
    assert!(search(SearchScope::Among(vec![])).await.is_empty());
}

#[tokio::test]
async fn settings_round_trip() {
    let (db, uid) = db().await;
    let mut s: FetchSettings = db.settings().await.unwrap();
    assert_eq!(s, FetchSettings::default());
    s.concurrency = 4;
    db.save_settings(&s).await.unwrap();
    assert_eq!(db.settings::<FetchSettings>().await.unwrap().concurrency, 4);
    db.reset_settings::<FetchSettings>().await.unwrap();
    assert_eq!(
        db.settings::<FetchSettings>().await.unwrap(),
        FetchSettings::default()
    );

    // Per-user settings are keyed by user and never leak between users.
    let other = db
        .create_user("other@example.com", "Other", "x", false)
        .await
        .unwrap()
        .id;
    let mut ui: UiSettings = db.user_settings(uid).await.unwrap();
    assert_eq!(ui, UiSettings::default());
    ui.unread_only = !ui.unread_only;
    db.save_user_settings(uid, &ui).await.unwrap();
    assert_eq!(db.user_settings::<UiSettings>(uid).await.unwrap(), ui);
    assert_eq!(
        db.user_settings::<UiSettings>(other).await.unwrap(),
        UiSettings::default()
    );
    db.reset_user_settings::<UiSettings>(uid).await.unwrap();
    assert_eq!(
        db.user_settings::<UiSettings>(uid).await.unwrap(),
        UiSettings::default()
    );
}

#[tokio::test]
async fn unsubscribe_keeps_starred_and_read_later_entries() {
    let (db, uid) = db().await;
    let folder_id = folder(&db, uid, "F", None).await;
    let f = feed(&db, uid, "https://keep.test/feed", Some(folder_id)).await;
    db.insert_feed_entries(f, &entries(4, "k")).await.unwrap();
    let ids: Vec<i64> = db
        .list_entries(uid, &EntryQuery::default())
        .await
        .unwrap()
        .entries
        .iter()
        .map(|e| e.id)
        .collect();
    db.set_entry_state(
        uid,
        &EntryStatePatch {
            ids: vec![ids[0]],
            starred: Some(true),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    db.set_entry_state(
        uid,
        &EntryStatePatch {
            ids: vec![ids[1]],
            read_later: Some(true),
            ..Default::default()
        },
    )
    .await
    .unwrap();

    db.delete_feed(f).await.unwrap();
    // Gone from the tree, timeline and counts…
    let tree = db.tree(uid).await.unwrap();
    assert_eq!((tree.total_unread, tree.folders[0].feeds.len()), (0, 0));
    assert!(
        db.list_entries(uid, &EntryQuery::default())
            .await
            .unwrap()
            .entries
            .is_empty()
    );
    assert!(db.due_feeds(i64::MAX, 10).await.unwrap().is_empty());
    // …but saved entries and the feed's identity survive.
    let starred = db
        .list_entries(
            uid,
            &EntryQuery {
                filter: Filter::Starred,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(starred.entries.len(), 1);
    let rl = db
        .list_entries(
            uid,
            &EntryQuery {
                filter: Filter::ReadLater,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(rl.entries.len(), 1);
    assert!(db.feed(f).await.unwrap().unsubscribed_at.is_some());
    assert!(matches!(db.delete_feed(f).await, Err(DbError::NotFound)));

    // Re-subscribing revives the same feed.
    let revived = db
        .insert_feed(NewFeed {
            user_id: uid,
            url: "https://keep.test/feed".into(),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(
        (revived.id, revived.unsubscribed_at, revived.paused),
        (f, None, false)
    );
    db.delete_feed(f).await.unwrap();

    // Unstarring everything lets the cleanup remove the feed for good.
    db.set_entry_state(
        uid,
        &EntryStatePatch {
            ids: ids.clone(),
            starred: Some(false),
            read_later: Some(false),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    db.purge_unsubscribed().await.unwrap();
    assert!(matches!(db.feed(f).await, Err(DbError::NotFound)));

    // A feed with nothing saved is removed immediately.
    let g = feed(&db, uid, "https://nothing.test/feed", None).await;
    db.insert_feed_entries(g, &entries(2, "n")).await.unwrap();
    db.delete_feed(g).await.unwrap();
    assert!(matches!(db.feed(g).await, Err(DbError::NotFound)));
}

#[tokio::test]
async fn view_narrows_folder_scope() {
    let (db, uid) = db().await;
    let f = folder(&db, uid, "Mixed", None).await;
    let a = feed(&db, uid, "https://articles.test/feed", Some(f)).await;
    let p = db
        .insert_feed(NewFeed {
            user_id: uid,
            url: "https://pics.test/feed".into(),
            folder_id: Some(f),
            view_type: lumen_db::ViewType::Pictures,
            ..Default::default()
        })
        .await
        .unwrap()
        .id;
    db.insert_feed_entries(a, &entries(3, "a")).await.unwrap();
    db.insert_feed_entries(p, &entries(2, "p")).await.unwrap();
    let q = |view| EntryQuery {
        folder_id: Some(f),
        view,
        ..Default::default()
    };
    assert_eq!(
        db.list_entries(uid, &q(None)).await.unwrap().entries.len(),
        5
    );
    assert_eq!(
        db.list_entries(uid, &q(Some(lumen_db::ViewType::Pictures)))
            .await
            .unwrap()
            .entries
            .len(),
        2
    );
    assert_eq!(
        db.list_entries(uid, &q(Some(lumen_db::ViewType::Articles)))
            .await
            .unwrap()
            .entries
            .len(),
        3
    );
}

#[tokio::test]
async fn mark_above_and_below_as_read() {
    let (db, uid) = db().await;
    let f = feed(&db, uid, "https://ab.test/feed", None).await;
    db.insert_feed_entries(f, &entries(10, "ab")).await.unwrap();
    // entries(): published_at = base + i * 1000, so i = 5 is the middle.
    let mid = 1_700_000_000_000 + 5 * 1000;
    let below = db
        .mark_scope_read(
            uid,
            &MarkReadRequest {
                scope: Scope::Feed(f),
                older_than: Some(mid),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(below.len(), 5);
    let above = db
        .mark_scope_read(
            uid,
            &MarkReadRequest {
                scope: Scope::Feed(f),
                newer_than: Some(mid),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(above.len(), 4);
    assert_eq!(
        db.tree(uid).await.unwrap().total_unread,
        1,
        "only the middle entry stays unread"
    );
}

#[tokio::test]
async fn playback_positions_and_social_content() {
    let (db, uid) = db().await;
    let f = feed(&db, uid, "https://pod.test/feed", None).await;
    let mut es = entries(2, "ep");
    es[0].content_html = Some("<p>Show notes</p>".into());
    db.insert_feed_entries(f, &es).await.unwrap();
    let page = db.list_entries(uid, &EntryQuery::default()).await.unwrap();
    let id = page.entries[0].id;
    assert!(
        page.entries
            .iter()
            .all(|e| e.content.is_none() && e.play_position.is_none())
    );

    db.save_playback(
        id,
        &Playback {
            position_secs: 42.5,
            duration_secs: Some(600.0),
            completed: false,
        },
    )
    .await
    .unwrap();
    let page = db
        .list_entries(
            uid,
            &EntryQuery {
                include_content: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let e = page.entries.iter().find(|e| e.id == id).unwrap();
    assert_eq!(e.play_position, Some(42.5));
    assert!(e.play_completed_at.is_none());
    let with_body = page.entries.iter().find(|e| e.content.is_some()).unwrap();
    assert_eq!(with_body.content.as_deref(), Some("<p>Show notes</p>"));
    assert_eq!(db.entry(id).await.unwrap().play_position, Some(42.5));

    // Completing keeps the first completion time; zero without completion clears.
    db.save_playback(
        id,
        &Playback {
            position_secs: 600.0,
            duration_secs: None,
            completed: true,
        },
    )
    .await
    .unwrap();
    let p = db.playback(id).await.unwrap().unwrap();
    assert!(p.completed);
    assert_eq!(p.duration_secs, Some(600.0));
    db.save_playback(
        id,
        &Playback {
            position_secs: 0.0,
            duration_secs: None,
            completed: false,
        },
    )
    .await
    .unwrap();
    assert!(db.playback(id).await.unwrap().is_none());
    assert!(matches!(
        db.save_playback(
            999_999,
            &Playback {
                position_secs: 1.0,
                duration_secs: None,
                completed: false
            }
        )
        .await,
        Err(DbError::NotFound)
    ));
}

#[tokio::test]
async fn hide_shorts_leaves_out_short_vertical_videos() {
    use lumen_db::{Media, MediaKind};
    let (db, uid) = db().await;
    let f = feed(&db, uid, "https://yt.test/feed", None).await;
    let video = |w, h, d| Media {
        kind: MediaKind::Video,
        url: "https://v.test/v.mp4".into(),
        mime: None,
        width: Some(w),
        height: Some(h),
        preview_url: None,
        duration_secs: d,
        blurhash: None,
    };
    let mut es = entries(5, "v");
    es[0].url = Some("https://www.youtube.com/shorts/abc".into());
    es[1].url = Some("https://www.youtube.com/watch?v=def".into());
    es[1].media = vec![video(640, 390, None)];
    es[2].media = vec![video(1080, 1920, Some(40))]; // vertical, short
    es[3].media = vec![video(1080, 1920, Some(900))]; // vertical, long
    es[4].url = None;
    db.insert_feed_entries(f, &es).await.unwrap();
    let titles = |hide| {
        let db = db.clone();
        async move {
            let mut t: Vec<String> = db
                .list_entries(
                    uid,
                    &EntryQuery {
                        hide_shorts: hide,
                        ..Default::default()
                    },
                )
                .await
                .unwrap()
                .entries
                .into_iter()
                .filter_map(|e| e.title)
                .collect();
            t.sort();
            t
        }
    };
    assert_eq!(titles(false).await.len(), 5);
    assert_eq!(
        titles(true).await,
        ["v entry 1", "v entry 3", "v entry 4"],
        "the /shorts/ link and the 40 s vertical video are hidden"
    );
}
