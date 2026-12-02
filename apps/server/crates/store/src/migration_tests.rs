//! Migrations that move data: run the earlier ones, put rows in as they were
//! then, run the one under test and check what it made of them.

use sqlx::{PgPool, Row};

use crate::MIGRATOR;

/// Runs every migration up to and including `version`.
async fn migrate_to(pool: &PgPool, from: i64, to: i64) {
    for m in MIGRATOR
        .iter()
        .filter(|m| m.version >= from && m.version <= to)
    {
        sqlx::raw_sql(m.sql.clone())
            .execute(pool)
            .await
            .unwrap_or_else(|e| panic!("migration {}: {e}", m.version));
    }
}

async fn id(pool: &PgPool, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(pool).await.unwrap()
}

/// A folder's category, hidden flag, parent and settings after 0017.
async fn folder(pool: &PgPool, id: i64) -> (i16, bool, Option<i64>, Option<String>) {
    let row = sqlx::query("SELECT category, hidden, parent_id, icon FROM folders WHERE id = $1")
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap();
    (row.get(0), row.get(1), row.get(2), row.get(3))
}

/// Where a subscription is after 0017: its folder and hidden flag.
async fn sub(pool: &PgPool, id: i64) -> (Option<i64>, bool) {
    let row = sqlx::query("SELECT folder_id, hidden FROM subscriptions WHERE id = $1")
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap();
    (row.get(0), row.get(1))
}

#[sqlx::test(migrations = false)]
async fn categories_and_hidden_0017(pool: PgPool) {
    migrate_to(&pool, 1, 16).await;
    sqlx::raw_sql(
        "INSERT INTO users (email, password_hash) VALUES ('a@example.com', 'x');
         INSERT INTO feeds (url) SELECT 'https://f' || n || '.example/feed' FROM generate_series(1, 12) n;
         -- News: two articles and a video (with an icon to copy).
         INSERT INTO folders (user_id, name, icon) VALUES (1, 'News', '📰');
         -- Tie: a social feed and a pictures feed.
         INSERT INTO folders (user_id, name) VALUES (1, 'Tie');
         -- Nested: articles at the top, a video in a subfolder.
         INSERT INTO folders (user_id, name) VALUES (1, 'Top');
         INSERT INTO folders (user_id, parent_id, name, hide_from_all) VALUES (1, 3, 'Sub', true);
         -- Empty, with a default view; empty without one.
         INSERT INTO folders (user_id, name, default_view) VALUES (1, 'Empty pictures', 2);
         INSERT INTO folders (user_id, name) VALUES (1, 'Empty');
         -- Only videos.
         INSERT INTO folders (user_id, name) VALUES (1, 'Clips');",
    )
    .execute(&pool)
    .await
    .unwrap();
    // (feed, folder, view, hide_from_all)
    let rows: [(i64, Option<i64>, i16, Option<bool>); 10] = [
        (1, Some(1), 0, None),
        (2, Some(1), 0, Some(false)),
        (3, Some(1), 3, Some(true)),
        (4, Some(2), 1, None),
        (5, Some(2), 2, None),
        (6, Some(3), 0, None),
        (7, Some(3), 0, None),
        (8, Some(4), 3, None),
        (9, Some(7), 3, None),
        (10, None, 4, Some(true)),
    ];
    for (feed, folder, view, hide) in rows {
        sqlx::query(
            "INSERT INTO subscriptions (user_id, feed_id, folder_id, view_type, hide_from_all)
             VALUES (1, $1, $2, $3, $4)",
        )
        .bind(feed)
        .bind(folder)
        .bind(view)
        .bind(hide)
        .execute(&pool)
        .await
        .unwrap();
    }
    migrate_to(&pool, 17, 17).await;

    // News stays Articles; its video moved to a Videos copy of News.
    assert_eq!(folder(&pool, 1).await.0, 0);
    assert_eq!(sub(&pool, 1).await, (Some(1), false));
    assert_eq!(sub(&pool, 2).await, (Some(1), false));
    let (video_folder, hidden) = sub(&pool, 3).await;
    assert!(hidden, "hide_from_all became hidden");
    let copy = video_folder.unwrap();
    assert_ne!(copy, 1);
    let (category, copy_hidden, parent, icon) = folder(&pool, copy).await;
    assert_eq!(
        (category, copy_hidden, parent, icon.as_deref()),
        (3, false, None, Some("📰"))
    );
    let name: String = sqlx::query_scalar("SELECT name FROM folders WHERE id = $1")
        .bind(copy)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(name, "News");

    // A tie goes to the first tied category (Social): the social feed
    // stays, the pictures feed moves to a Pictures copy; no empty folder.
    assert_eq!(folder(&pool, 2).await.0, 1);
    assert_eq!(sub(&pool, 4).await.0, Some(2));
    let f = sub(&pool, 5).await.0.unwrap();
    assert_ne!(f, 2);
    assert_eq!(folder(&pool, f).await.0, 2);

    // Nested: the whole tree is Articles; the video moved to a copy of the
    // path (Top › Sub) in Videos, keeping the subfolder's hidden flag.
    assert_eq!(folder(&pool, 3).await.0, 0);
    assert_eq!(folder(&pool, 4).await, (0, true, Some(3), None));
    let sub_copy = sub(&pool, 8).await.0.unwrap();
    let (category, hidden, top_copy, _) = folder(&pool, sub_copy).await;
    assert_eq!((category, hidden), (3, true));
    let top_copy = top_copy.unwrap();
    assert_ne!(top_copy, 3);
    assert_eq!(folder(&pool, top_copy).await, (3, false, None, None));

    // Empty folders: their default view, else Articles; Clips is Videos.
    assert_eq!(folder(&pool, 5).await.0, 2);
    assert_eq!(folder(&pool, 6).await.0, 0);
    assert_eq!(folder(&pool, 7).await.0, 3);
    assert_eq!(sub(&pool, 9).await, (Some(7), false));
    // A top-level feed keeps its place; its flag became hidden.
    assert_eq!(sub(&pool, 10).await, (None, true));

    // The old columns are gone and every folder holds one category.
    let mismatched = id(
        &pool,
        "SELECT count(*) FROM subscriptions s JOIN folders f ON f.id = s.folder_id
         WHERE f.category <> s.view_type",
    )
    .await;
    assert_eq!(mismatched, 0);
    let old_columns = id(
        &pool,
        "SELECT count(*) FROM information_schema.columns
         WHERE column_name IN ('hide_from_all', 'default_view')",
    )
    .await;
    assert_eq!(old_columns, 0);
    // Hidden feeds: the hidden subscriptions and the one in the hidden
    // subfolder's copy.
    let mut hidden: Vec<i64> =
        sqlx::query_scalar("SELECT feed_id FROM hidden_feeds(1) ORDER BY feed_id")
            .fetch_all(&pool)
            .await
            .unwrap();
    hidden.sort_unstable();
    assert_eq!(hidden, vec![3, 8, 10]);
}

#[sqlx::test(migrations = false)]
async fn usernames_0019(pool: PgPool) {
    migrate_to(&pool, 1, 18).await;
    let long = "x".repeat(40);
    let emails = [
        "Ana@Example.com".to_owned(),
        "ana@other.org".to_owned(),
        "Ana2@x.io".to_owned(),
        "ana@third.net".to_owned(),
        "ab@x.io".to_owned(),
        "a+b.c@x.io".to_owned(),
        format!("{long}@x.io"),
        format!("{long}@y.io"),
        "josé@x.io".to_owned(),
        "名前@x.io".to_owned(),
        "名@y.io".to_owned(),
    ];
    for email in &emails {
        sqlx::query("INSERT INTO users (email, password_hash) VALUES ($1, 'x')")
            .bind(email)
            .execute(&pool)
            .await
            .unwrap();
    }
    sqlx::raw_sql("INSERT INTO sessions (user_id, token_hash, kind) VALUES (1, 'h', 'browser')")
        .execute(&pool)
        .await
        .unwrap();
    migrate_to(&pool, 19, 19).await;

    let names: Vec<String> = sqlx::query_scalar("SELECT username FROM users ORDER BY id")
        .fetch_all(&pool)
        .await
        .unwrap();
    let x32 = "x".repeat(32);
    let x31_2 = format!("{}2", "x".repeat(31));
    assert_eq!(
        names,
        [
            "Ana", "ana2", "Ana22", "ana3", "ab_user", "ab.c", &x32, &x31_2, "jos", "user",
            "user2",
        ]
    );
    // Sessions and everything else stay with their accounts.
    assert_eq!(id(&pool, "SELECT user_id FROM sessions").await, 1);
    // From now on the rule holds, case-insensitively unique.
    for bad in ["has space", "ab", "me@example.com"] {
        sqlx::query("UPDATE users SET username = $1 WHERE id = 1")
            .bind(bad)
            .execute(&pool)
            .await
            .unwrap_err();
    }
    sqlx::query("UPDATE users SET username = 'ANA2' WHERE id = 1")
        .execute(&pool)
        .await
        .unwrap_err();
    assert_eq!(id(&pool, "SELECT count(*) FROM known_devices").await, 0);
}
