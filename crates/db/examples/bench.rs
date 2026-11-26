//! Database benchmark for the budgets in docs/PERFORMANCE.md.
//!
//! Builds a library of N entries (default 100,000) in a temporary SQLite file
//! (WAL, the same settings the server uses), then times the timeline and
//! search queries. Exits non-zero when a budgeted query's median is over its
//! budget, so CI can run it.
//!
//! ```bash
//! cargo run --release -p lumen-db --example bench -- [--entries 100000] [--runs 20] [--keep]
//! ```
//!
//! `--keep` leaves the database file in place (its path is printed) for
//! `EXPLAIN QUERY PLAN` and other digging.

use std::time::{Duration, Instant};

use lumen_db::{
    Db, NewEntry,
    entries::{EntryQuery, Filter, MarkReadRequest, Scope, SearchScope},
    feeds::NewFeed,
    folders::NewFolder,
};

const FEEDS: usize = 200;
const PAGE: i64 = 60;
const SEARCH_LIMIT: i64 = 50;
/// Entries a feed adds per poll; feeds are inserted round-robin so ids grow
/// roughly with time, as they do on a live server.
const BATCH: usize = 25;
const DAY_MS: i64 = 86_400_000;
const SPAN_MS: i64 = 730 * DAY_MS;
/// Injected into roughly one entry in 2,000 for the rare-word search.
const RARE_WORD: &str = "quasar";

/// Function words: about a third of all words, as in real prose.
const STOPWORDS: &str = "\
    the of and to a in is that for it on with as was at by this from are be or an but not we \
    how why what";

/// Content words, most frequent first (picks lean slightly towards the start,
/// so the first word is in roughly 40% of entries and the last in 20%).
const WORDS: &str = "\
    release new update open source data rust people year first time design security report \
    world city music science space energy market company team users app web browser model \
    research study climate policy game film review guide today week launch version support \
    feature performance server database network privacy phone camera battery chip cloud \
    storage search language compiler library framework kernel linux windows android apple \
    google microsoft startup funding election government court health food travel history \
    art photo video podcast episode interview book story writing code bug fix patch \
    vulnerability attack password encryption protocol standard email feed reader news blog \
    post comment community project maintainer contributor conference talk slides notes idea \
    problem solution approach system architecture memory speed latency cache index query \
    async thread process build test deploy container docker cluster edge mobile desktop \
    keyboard screen display audio sound light color type font layout animation motion \
    interface experience product price cost budget economy trade bank money crypto planet \
    moon mars telescope galaxy physics biology chemistry ocean forest river mountain weather \
    storm heat winter summer garden coffee recipe kitchen bicycle train car electric solar \
    wind nuclear grid factory robot drone satellite rocket mission crew station orbit signal \
    radio antenna wireless fiber router printer paper museum gallery concert album guitar \
    piano song festival theatre dance sport football tennis race season league player coach \
    school student teacher university lab experiment result analysis chart map tool plugin \
    extension shortcut workflow";

const SYLLABLES: &str = "\
    ka lo mi ter van dor sel bri nox ul fen ra tis mo gal pe ri zen ho lu dra kin set po vel \
    ma nor ix";

const FOLDERS: &[(&str, Option<usize>)] = &[
    ("Tech", None),
    ("Rust", Some(0)),
    ("News", None),
    ("Science", None),
    ("Design", None),
    ("Podcasts", None),
];

/// Tiny deterministic PRNG (PCG-style LCG); no dependency needed.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }
    /// Uniform in `0..n`.
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    /// Uniform in `[0, 1)`.
    fn unit(&mut self) -> f64 {
        (self.next() as f64) / ((1u64 << 31) as f64)
    }
}

struct TextGen {
    rng: Lcg,
    stop: Vec<&'static str>,
    common: Vec<&'static str>,
    tail: Vec<String>,
}

impl TextGen {
    fn new(seed: u64) -> Self {
        let mut rng = Lcg(seed);
        let syllables: Vec<&str> = SYLLABLES.split_whitespace().collect();
        // A long tail of made-up words, like names and jargon in real feeds.
        let tail = (0..8000)
            .map(|_| {
                let n = 2 + rng.below(2);
                (0..n)
                    .map(|_| syllables[rng.below(syllables.len())])
                    .collect()
            })
            .collect();
        Self {
            rng,
            stop: STOPWORDS.split_whitespace().collect(),
            common: WORDS.split_whitespace().collect(),
            tail,
        }
    }

    fn word(&mut self) -> &str {
        let pick = self.rng.unit();
        if pick < 0.35 {
            let u = self.rng.unit();
            self.stop[(u * u * self.stop.len() as f64) as usize]
        } else if pick < 0.8 {
            let u = self.rng.unit().powf(1.1);
            self.common[(u * self.common.len() as f64) as usize]
        } else {
            let i = self.rng.below(self.tail.len());
            &self.tail[i]
        }
    }

    fn words(&mut self, n: usize) -> String {
        let mut s = String::new();
        for i in 0..n {
            if i > 0 {
                s.push(' ');
            }
            let w = self.word().to_string();
            s.push_str(&w);
        }
        s
    }

    fn sentence(&mut self) -> String {
        let n = 6 + self.rng.below(11);
        let mut s = self.words(n);
        if let Some(c) = s.get_mut(0..1) {
            c.make_ascii_uppercase();
        }
        s.push('.');
        s
    }

    fn title(&mut self) -> String {
        let n = 4 + self.rng.below(7);
        let mut s = self.words(n);
        if let Some(c) = s.get_mut(0..1) {
            c.make_ascii_uppercase();
        }
        s
    }

    fn summary(&mut self) -> String {
        format!("{} {}", self.sentence(), self.sentence())
    }

    fn content(&mut self, rare: bool) -> String {
        let paragraphs = 2 + self.rng.below(4);
        let mut html = String::new();
        for p in 0..paragraphs {
            html.push_str("<p>");
            let sentences = 2 + self.rng.below(4);
            for s in 0..sentences {
                if s > 0 {
                    html.push(' ');
                }
                html.push_str(&self.sentence());
            }
            if rare && p == 0 {
                html.push_str(" A ");
                html.push_str(RARE_WORD);
                html.push_str(" appears.");
            }
            html.push_str("</p>\n");
        }
        html
    }
}

struct Stats {
    median: Duration,
    p95: Duration,
}

fn summarize(mut samples: Vec<Duration>) -> Stats {
    samples.sort();
    let at = |q: f64| samples[((samples.len() - 1) as f64 * q).round() as usize];
    Stats {
        median: at(0.5),
        p95: at(0.95),
    }
}

/// Runs `f` a few times to warm the cache, then `runs` times measured.
async fn measure<F, Fut>(runs: usize, mut f: F) -> Stats
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = usize>,
{
    for _ in 0..3 {
        f().await;
    }
    let mut samples = Vec::with_capacity(runs);
    for _ in 0..runs {
        let t = Instant::now();
        std::hint::black_box(f().await);
        samples.push(t.elapsed());
    }
    summarize(samples)
}

struct Row {
    name: String,
    rows: usize,
    stats: Stats,
    budget: Option<Duration>,
}

fn ms(d: Duration) -> String {
    format!("{:.2} ms", d.as_secs_f64() * 1000.0)
}

struct Args {
    entries: usize,
    runs: usize,
    keep: bool,
}

fn parse_args() -> Args {
    let mut entries = 100_000;
    let mut runs = 20;
    let mut keep = false;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut value = |name: &str| -> usize {
            args.next()
                .and_then(|v| v.replace('_', "").parse().ok())
                .unwrap_or_else(|| {
                    eprintln!("{name} needs a number");
                    std::process::exit(2)
                })
        };
        match a.as_str() {
            "--entries" => entries = value("--entries"),
            "--runs" => runs = value("--runs").max(1),
            "--keep" => keep = true,
            "-h" | "--help" => {
                println!("usage: bench [--entries N] [--runs N] [--keep]");
                std::process::exit(0);
            }
            other => {
                eprintln!("unknown argument: {other}");
                std::process::exit(2);
            }
        }
    }
    Args {
        entries: entries.max(FEEDS),
        runs,
        keep,
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let Args {
        entries: n,
        runs,
        keep,
    } = parse_args();
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("lumen-bench.db");
    let db = Db::open(&path).await?;
    let uid = db
        .create_user("bench@example.com", "Bench", "x", true)
        .await?
        .id;

    // ── Library: folders and feeds ─────────────────────────────────────────
    let mut folder_ids: Vec<i64> = vec![];
    for (name, parent) in FOLDERS {
        let f = db
            .create_folder(
                uid,
                NewFolder {
                    name: (*name).into(),
                    parent_id: parent.map(|p| folder_ids[p]),
                    ..Default::default()
                },
            )
            .await?;
        folder_ids.push(f.id);
    }
    let mut feed_ids = vec![];
    for i in 0..FEEDS {
        // Every seventh feed is outside any folder.
        let folder_id = folder_ids.get(i % (FOLDERS.len() + 1)).copied();
        let f = db
            .insert_feed(NewFeed {
                user_id: uid,
                url: format!("https://feed{i}.example/rss"),
                title: Some(format!("Feed {i}")),
                folder_id,
                ..Default::default()
            })
            .await?;
        feed_ids.push(f.id);
    }

    // Feed volume is skewed: a few busy feeds, many quiet ones.
    let weights: Vec<f64> = (0..FEEDS).map(|i| 1.0 / (1.0 + (i % 25) as f64)).collect();
    let total: f64 = weights.iter().sum();
    let mut counts: Vec<usize> = weights
        .iter()
        .map(|w| ((w / total) * n as f64) as usize)
        .collect();
    let short = n - counts.iter().sum::<usize>();
    for c in counts.iter_mut().take(short) {
        *c += 1;
    }

    // ── Entries ────────────────────────────────────────────────────────────
    println!("Inserting {n} entries into {FEEDS} feeds…");
    let mut text = TextGen::new(0x5eed);
    let now = lumen_db::now_ms();
    let start_ts = now - SPAN_MS;
    let mut made = vec![0usize; FEEDS];
    let mut serial = 0usize;
    let mut insert_time = Duration::ZERO;
    let mut inserted = 0usize;
    loop {
        let mut any = false;
        for f in 0..FEEDS {
            let remaining = counts[f] - made[f];
            if remaining == 0 {
                continue;
            }
            any = true;
            let take = remaining.min(BATCH);
            let batch: Vec<NewEntry> = (made[f]..made[f] + take)
                .map(|k| {
                    serial += 1;
                    let step = SPAN_MS / counts[f] as i64;
                    let jitter = (text.rng.next() as i64) % (step / 2 + 1);
                    // About 2% of items have no date and sort by insertion time.
                    let published =
                        (text.rng.below(50) != 0).then_some(start_ts + k as i64 * step + jitter);
                    NewEntry {
                        guid: format!("feed{f}-{k}"),
                        url: Some(format!("https://feed{f}.example/posts/{k}")),
                        title: Some(text.title()),
                        author: Some(text.words(2)),
                        description: Some(text.summary()),
                        content_html: Some(text.content(serial.is_multiple_of(2000))),
                        published_at: published,
                        ..Default::default()
                    }
                })
                .collect();
            let t = Instant::now();
            inserted += db
                .insert_feed_entries(feed_ids[f], &batch)
                .await?
                .inserted
                .len();
            insert_time += t.elapsed();
            made[f] += take;
        }
        if !any {
            break;
        }
    }
    assert_eq!(inserted, n, "every generated entry should be new");

    // Reading state: most older entries are read, about a third of the last
    // two months is; 1% are starred.
    let cutoff = now - 60 * DAY_MS;
    sqlx::query(
        "UPDATE entries SET read_at = ?1
         WHERE (COALESCE(published_at, inserted_at) < ?2 AND (id * 7919) % 20 != 0)
            OR (COALESCE(published_at, inserted_at) >= ?2 AND (id * 7919) % 10 < 3)",
    )
    .bind(now)
    .bind(cutoff)
    .execute(&db.pool)
    .await?;
    sqlx::query("UPDATE entries SET starred_at = ?1 WHERE (id * 104729) % 100 = 0")
        .bind(now)
        .execute(&db.pool)
        .await?;
    sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
        .execute(&db.pool)
        .await?;

    let unread: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM entries WHERE read_at IS NULL")
        .fetch_one(&db.pool)
        .await?;
    let file_size = ["", "-wal", "-shm"]
        .iter()
        .filter_map(|s| std::fs::metadata(format!("{}{s}", path.display())).ok())
        .map(|m| m.len())
        .sum::<u64>();
    println!(
        "Inserted {n} entries in {:.1} s: {:.0} entries/s ({unread} unread)",
        insert_time.as_secs_f64(),
        n as f64 / insert_time.as_secs_f64()
    );
    println!(
        "Database file: {:.1} MB ({file_size} bytes)",
        file_size as f64 / 1_048_576.0
    );

    // ── Queries ────────────────────────────────────────────────────────────
    let list_budget = Some(Duration::from_millis(50));
    let search_budget = Some(Duration::from_millis(100));
    let busy_feed = feed_ids[0];
    let tech = folder_ids[0];
    let mut table: Vec<Row> = vec![];

    let unread_page = |scope: Scope| {
        let mut q = EntryQuery {
            filter: Filter::Unread,
            limit: Some(PAGE),
            ..Default::default()
        };
        match scope {
            Scope::Feed(id) => q.feed_id = Some(id),
            Scope::Folder(id) => q.folder_id = Some(id),
            _ => {}
        }
        q
    };
    for (name, scope) in [
        ("First page of 60, unread, all", Scope::All),
        ("First page of 60, unread, one feed", Scope::Feed(busy_feed)),
        ("First page of 60, unread, one folder", Scope::Folder(tech)),
    ] {
        let q = unread_page(scope);
        let rows = db.list_entries(uid, &q).await?.entries.len();
        let stats = measure(runs, || async {
            db.list_entries(uid, &q).await.unwrap().entries.len()
        })
        .await;
        table.push(Row {
            name: name.into(),
            rows,
            stats,
            budget: list_budget,
        });
    }

    // Page 100 of the whole timeline, following cursors as the client does.
    let mut q = EntryQuery {
        limit: Some(PAGE),
        ..Default::default()
    };
    let mut pages = 1;
    while pages < 100 {
        match db.list_entries(uid, &q).await?.next_cursor {
            Some(c) => q.cursor = Some(c),
            None => break,
        }
        pages += 1;
    }
    let rows = db.list_entries(uid, &q).await?.entries.len();
    let stats = measure(runs, || async {
        db.list_entries(uid, &q).await.unwrap().entries.len()
    })
    .await;
    table.push(Row {
        name: format!("Page {pages} of 60 via cursor, all"),
        rows,
        stats,
        budget: list_budget,
    });

    // Search cost grows with the number of matches (every match is ranked),
    // so each row shows how many entries match. A word in nearly every entry
    // is reported without a budget: it is the worst case, not a typical search.
    for (label, term, budget) in [
        ("common word", "release", search_budget),
        ("rare word", RARE_WORD, search_budget),
        ("two words", "rust compiler", search_budget),
        ("stopword, worst case", "the", None),
    ] {
        let fts = lumen_db::entries::to_fts_query(term).expect("search terms");
        let matches: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM entries_fts WHERE entries_fts MATCH ?")
                .bind(&fts)
                .fetch_one(&db.pool)
                .await?;
        let rows = db
            .search_entries(uid, term, &SearchScope::Library, SEARCH_LIMIT)
            .await?
            .len();
        let stats = measure(runs, || async {
            db.search_entries(uid, term, &SearchScope::Library, SEARCH_LIMIT)
                .await
                .unwrap()
                .len()
        })
        .await;
        table.push(Row {
            name: format!("Search, {label} \"{term}\" ({matches} hits)"),
            rows,
            stats,
            budget,
        });
    }

    // Mark one feed read; its entries are made unread again (untimed) first.
    let req = MarkReadRequest {
        scope: Scope::Feed(busy_feed),
        ..Default::default()
    };
    let mut samples = vec![];
    let mut rows = 0;
    for i in 0..runs + 3 {
        sqlx::query("UPDATE entries SET read_at = NULL WHERE feed_id = ?")
            .bind(busy_feed)
            .execute(&db.pool)
            .await?;
        let t = Instant::now();
        rows = db.mark_scope_read(uid, &req).await?.len();
        if i >= 3 {
            samples.push(t.elapsed());
        }
    }
    table.push(Row {
        name: "Mark one feed read".into(),
        rows,
        stats: summarize(samples),
        budget: None,
    });

    // ── Report ─────────────────────────────────────────────────────────────
    println!("\n{n} entries, {runs} runs each (after 3 warm-up runs)\n");
    println!(
        "{:<50} {:>6} {:>11} {:>11} {:>9}  result",
        "query", "rows", "median", "p95", "budget"
    );
    println!("{}", "-".repeat(98));
    let mut failed = 0;
    for r in &table {
        let (budget, verdict) = match r.budget {
            Some(b) if r.stats.median > b => {
                failed += 1;
                (format!("{} ms", b.as_millis()), "OVER BUDGET")
            }
            Some(b) => (format!("{} ms", b.as_millis()), "ok"),
            None => ("-".into(), "-"),
        };
        println!(
            "{:<50} {:>6} {:>11} {:>11} {:>9}  {verdict}",
            r.name,
            r.rows,
            ms(r.stats.median),
            ms(r.stats.p95),
            budget
        );
    }
    db.pool.close().await;
    if keep {
        println!(
            "\nDatabase kept at {}",
            dir.keep().join("lumen-bench.db").display()
        );
    }
    if failed > 0 {
        eprintln!(
            "\n{failed} quer{} over budget",
            if failed == 1 { "y" } else { "ies" }
        );
        std::process::exit(1);
    }
    println!("\nAll budgets met.");
    Ok(())
}
