//! "Export your data": one JSON download with everything an account holds,
//! so it can be kept or moved elsewhere. Subscriptions also come as OPML
//! (inside the JSON), which other readers import.
//!
//! Whole-server backups are `pg_dump`'s job (see `apps/server/README.md`);
//! this never reads another account's data.
//!
//! The file is read from the database first (so a failure is still an
//! error answer), then written out as it is sent, a chunk at a time: each
//! saved entry and highlight is let go once written, so the data is held
//! once and the file itself never whole. A client that keeps the connection
//! but takes nothing for two minutes is given up on: the writer's thread
//! and the export are let go, and the answer ends with an error.

use std::{
    io::{self, Write},
    time::Duration,
};

use axum::{
    body::Body,
    extract::{Query, State},
    http::{HeaderValue, header},
    response::{IntoResponse, Response},
};
use bytes::Bytes;
use chrono::{DateTime, Utc};
use lumen_core::opml::{self, OpmlDoc};
use lumen_store::{Folder, HiddenFeeds, HighlightQuery, ListedHighlight, SavedEntry, Subscription};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;
use utoipa::{IntoParams, ToSchema};

use crate::{
    AppState,
    auth::CurrentUser,
    discovery::SCRAPE_SCHEME,
    error::{ApiResult, ErrorBody},
    feeds::{ExportOptions, opml_level},
    hidden::require_unlocked,
    library::load_library,
    preferences::Preferences,
    rules::{Rule, visible_rules},
};

/// Most saved entries in one export.
pub const MAX_SAVED_ENTRIES: i64 = 50_000;
/// About this much of the file is sent at a time.
const CHUNK: usize = 64 * 1024;
/// Chunks written ahead of the client.
const CHUNKS_AHEAD: usize = 4;
/// How long the client may go without taking a chunk before the export is
/// given up.
const STALL: Duration = Duration::from_secs(120);

#[derive(Debug, Serialize, ToSchema)]
pub struct ExportAccount {
    pub username: String,
    pub name: String,
    pub created_at: DateTime<Utc>,
}

/// Everything an account holds.
#[derive(Debug, Serialize, ToSchema)]
pub struct DataExport {
    /// Always `lumen-export`.
    pub format: &'static str,
    /// The layout's version; it changes only when fields are removed or
    /// change meaning.
    pub version: u32,
    pub exported_at: DateTime<Utc>,
    pub account: ExportAccount,
    /// The subscriptions as an OPML document (as `GET /api/v1/opml`).
    pub subscriptions_opml: String,
    pub folders: Vec<Folder>,
    pub subscriptions: Vec<Subscription>,
    /// Starred and read-later entries, most recently saved first.
    pub saved_entries: Vec<SavedEntry>,
    pub rules: Vec<Rule>,
    pub preferences: Preferences,
    /// Highlighted passages with their notes and entries, newest first.
    pub highlights: Vec<ListedHighlight>,
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ExportQuery {
    /// Include hidden feeds and folders, and what they hold. Needs hidden
    /// feeds unlocked (403 `hidden_locked` otherwise).
    #[serde(default)]
    pub include_hidden: bool,
}

/// Download everything in your account as one JSON file.
///
/// Subscriptions (also as OPML), folders, starred and read-later entries,
/// rules, preferences and highlights; hidden feeds and what they hold only
/// with `include_hidden`. Limited to a few exports an hour.
#[utoipa::path(get, path = "/api/v1/account/export", tag = "account", params(ExportQuery),
    responses(
        (status = 200, body = DataExport, description = "A JSON attachment"),
        (status = 403, body = ErrorBody),
        (status = 429, body = ErrorBody)))]
pub async fn export(
    State(s): State<AppState>,
    me: CurrentUser,
    Query(q): Query<ExportQuery>,
) -> ApiResult<Response> {
    if q.include_hidden {
        require_unlocked(&me)?;
    }
    s.limits.take_export(me.id)?;
    let user = s.store.user(me.id).await?;
    let library = load_library(&s, me.id, q.include_hidden).await?;
    let (folders, subscriptions) = (library.folders, library.subscriptions);
    // As `GET /opml`: page-to-feed feeds only work in Lumen (they are in
    // `subscriptions` below).
    let opml_subscriptions: Vec<Subscription> = subscriptions
        .iter()
        .filter(|sub| !sub.url.starts_with(SCRAPE_SCHEME))
        .cloned()
        .collect();
    let subscriptions_opml = opml::export(&OpmlDoc {
        title: Some("Lumen subscriptions".into()),
        root: opml_level(
            &s,
            ExportOptions::default(),
            None,
            &folders,
            &opml_subscriptions,
        ),
    });
    let body = DataExport {
        format: "lumen-export",
        // 2: two collections were removed (ADR 0017). 3: folders have a
        // category, `hide_from_all` became `hidden` (ADR 0018).
        version: 3,
        exported_at: Utc::now(),
        account: ExportAccount {
            username: user.username,
            name: user.name,
            created_at: user.created_at,
        },
        subscriptions_opml,
        folders,
        subscriptions,
        saved_entries: s
            .store
            .saved_entries(me.id, MAX_SAVED_ENTRIES, q.include_hidden)
            .await?,
        rules: visible_rules(&s, me.id, q.include_hidden)
            .await?
            .into_iter()
            .map(Rule::from)
            .collect(),
        preferences: s.store.preferences(me.id).await?.into(),
        highlights: s
            .store
            .highlights(
                me.id,
                &HighlightQuery {
                    limit: lumen_store::highlights::MAX_PER_USER,
                    hidden: if q.include_hidden {
                        HiddenFeeds::Include
                    } else {
                        HiddenFeeds::Exclude
                    },
                    ..Default::default()
                },
            )
            .await?,
    };
    let name = format!(
        "attachment; filename=\"lumen-export-{}.json\"",
        Utc::now().format("%Y-%m-%d")
    );
    let rx = stream_export(body, me.id, STALL).await;
    let mut resp = Body::from_stream(ReceiverStream::new(rx)).into_response();
    let h = resp.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    h.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&name).expect("ASCII"),
    );
    Ok(resp)
}

/// Writes `body` out on the blocking pool, a chunk at a time as the client
/// takes them. A client that takes none for `stall` (it keeps the
/// connection but stopped reading) is given up on: the writer ends and lets
/// go of the export, and the answer ends with an error after the chunks
/// already written.
async fn stream_export(
    body: DataExport,
    user: i64,
    stall: Duration,
) -> mpsc::Receiver<io::Result<Bytes>> {
    let (tx, rx) = mpsc::channel(CHUNKS_AHEAD + 1);
    // A place kept for the error that ends a failed answer, so sending it
    // never waits behind chunks the client doesn't take.
    let last = tx.clone().reserve_owned().await.ok();
    let runtime = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        let mut out = Chunks {
            buf: Vec::with_capacity(CHUNK),
            tx,
            runtime,
            stall,
        };
        let failed = match write_export(body, &mut out).and_then(|()| out.send()) {
            Ok(()) => {
                tracing::info!(user, "data exported");
                return;
            }
            // The client went away; nothing to tell it.
            Err(e) if e.kind() == io::ErrorKind::BrokenPipe => return,
            Err(e) if e.kind() == io::ErrorKind::TimedOut => {
                tracing::info!(
                    user,
                    "a data export was given up: the client stopped reading"
                );
                e
            }
            Err(e) => {
                tracing::error!(user, error = %e, "writing a data export failed");
                e
            }
        };
        // Ends the answer with an error, so the file is seen to be cut short.
        if let Some(last) = last {
            last.send(Err(failed));
        }
    });
    rx
}

/// Collects the file and sends it on a chunk at a time.
struct Chunks {
    buf: Vec<u8>,
    tx: mpsc::Sender<io::Result<Bytes>>,
    /// To wait for the client from the blocking pool, with a deadline.
    runtime: tokio::runtime::Handle,
    /// How long the client may take to make room for a chunk.
    stall: Duration,
}

impl Chunks {
    /// Sends what is collected: `BrokenPipe` once the client is gone,
    /// `TimedOut` when it takes nothing for [`Self::stall`].
    fn send(&mut self) -> io::Result<()> {
        if self.buf.is_empty() {
            return Ok(());
        }
        let chunk = std::mem::replace(&mut self.buf, Vec::with_capacity(CHUNK));
        let sent = self.runtime.block_on(tokio::time::timeout(
            self.stall,
            self.tx.send(Ok(chunk.into())),
        ));
        match sent {
            Ok(Ok(())) => Ok(()),
            Ok(Err(_)) => Err(io::ErrorKind::BrokenPipe.into()),
            Err(_) => Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "the client took nothing for too long",
            )),
        }
    }
}

impl Write for Chunks {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.buf.extend_from_slice(data);
        if self.buf.len() >= CHUNK {
            self.send()?;
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Writes `export` as the JSON object [`DataExport`] serialises to, field
/// by field, letting go of each saved entry and highlight once written.
fn write_export(export: DataExport, out: &mut impl Write) -> io::Result<()> {
    // Every field, so a new one can't be left out.
    let DataExport {
        format,
        version,
        exported_at,
        account,
        subscriptions_opml,
        folders,
        subscriptions,
        saved_entries,
        rules,
        preferences,
        highlights,
    } = export;
    out.write_all(b"{")?;
    field(out, "format", &format)?;
    out.write_all(b",")?;
    field(out, "version", &version)?;
    out.write_all(b",")?;
    field(out, "exported_at", &exported_at)?;
    out.write_all(b",")?;
    field(out, "account", &account)?;
    out.write_all(b",")?;
    field(out, "subscriptions_opml", &subscriptions_opml)?;
    out.write_all(b",")?;
    field(out, "folders", &folders)?;
    out.write_all(b",")?;
    field(out, "subscriptions", &subscriptions)?;
    out.write_all(b",")?;
    list(out, "saved_entries", saved_entries)?;
    out.write_all(b",")?;
    field(out, "rules", &rules)?;
    out.write_all(b",")?;
    field(out, "preferences", &preferences)?;
    out.write_all(b",")?;
    list(out, "highlights", highlights)?;
    out.write_all(b"}")
}

fn field<T: Serialize + ?Sized>(out: &mut impl Write, name: &str, value: &T) -> io::Result<()> {
    serde_json::to_writer(&mut *out, name)?;
    out.write_all(b":")?;
    serde_json::to_writer(&mut *out, value)?;
    Ok(())
}

/// A list, each item dropped once it is written.
fn list<T: Serialize>(out: &mut impl Write, name: &str, items: Vec<T>) -> io::Result<()> {
    serde_json::to_writer(&mut *out, name)?;
    out.write_all(b":[")?;
    for (i, item) in items.into_iter().enumerate() {
        if i > 0 {
            out.write_all(b",")?;
        }
        serde_json::to_writer(&mut *out, &item)?;
    }
    out.write_all(b"]")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> DataExport {
        sample_of(3)
    }

    /// An export with `n` saved entries, entry i holding i * 40 KB of text.
    fn sample_of(n: usize) -> DataExport {
        let at = "2026-11-30T08:00:00Z".parse().unwrap();
        DataExport {
            format: "lumen-export",
            version: 3,
            exported_at: at,
            account: ExportAccount {
                username: "sample.reader".into(),
                name: "Sam \"Reader\"".into(),
                created_at: at,
            },
            subscriptions_opml: "<opml version=\"2.0\"/>".into(),
            folders: vec![],
            subscriptions: vec![],
            saved_entries: (0..n)
                .map(|i| SavedEntry {
                    feed_url: format!("https://feeds.example/{i}"),
                    feed_title: "Feed".into(),
                    url: Some(format!("https://example.com/{i}")),
                    title: Some(format!("Entry {i} \u{2014} ünïcode")),
                    author: None,
                    published_at: Some(at),
                    starred_at: Some(at),
                    read_later_at: None,
                    summary: None,
                    content_html: Some("<p>x</p>".repeat(i * 5_000)),
                })
                .collect(),
            rules: vec![],
            preferences: Preferences {
                prefs: serde_json::Map::from_iter([("lumen.theme".into(), "dark".into())]),
                version: 2,
                updated_at: None,
            },
            highlights: vec![],
        }
    }

    /// The streamed file is exactly what serialising [`DataExport`] gives.
    #[test]
    fn writes_what_the_schema_says() {
        let mut written = Vec::new();
        write_export(sample(), &mut written).unwrap();
        let streamed: serde_json::Value = serde_json::from_slice(&written).unwrap();
        assert_eq!(streamed, serde_json::to_value(sample()).unwrap());
        // Field order too.
        assert_eq!(written, serde_json::to_vec(&sample()).unwrap());
    }

    /// Sent in chunks of about [`CHUNK`]; stops once the client is gone.
    #[tokio::test(flavor = "multi_thread")]
    async fn sends_in_chunks_and_stops_when_the_client_goes() {
        let (tx, mut rx) = mpsc::channel(CHUNKS_AHEAD);
        let runtime = tokio::runtime::Handle::current();
        let writer = tokio::task::spawn_blocking(move || {
            let mut out = Chunks {
                buf: Vec::new(),
                tx,
                runtime,
                stall: STALL,
            };
            write_export(sample(), &mut out).and_then(|()| out.send())
        });
        let mut file = Vec::new();
        let mut chunks = 0;
        while let Some(chunk) = rx.recv().await {
            let chunk = chunk.unwrap();
            assert!(chunk.len() < 2 * CHUNK, "{}", chunk.len());
            file.extend_from_slice(&chunk);
            chunks += 1;
        }
        writer.await.unwrap().unwrap();
        assert!(chunks > 1, "{chunks}");
        assert_eq!(file, serde_json::to_vec(&sample()).unwrap());

        // Far more than the channel holds, so the writer is still writing
        // when the client goes, however the threads are scheduled.
        let (tx, mut rx) = mpsc::channel(1);
        let runtime = tokio::runtime::Handle::current();
        let writer = tokio::task::spawn_blocking(move || {
            let mut out = Chunks {
                buf: Vec::new(),
                tx,
                runtime,
                stall: STALL,
            };
            write_export(sample_of(12), &mut out).and_then(|()| out.send())
        });
        rx.recv().await.unwrap().unwrap();
        drop(rx);
        let e = writer.await.unwrap().unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::BrokenPipe);
    }

    /// A client that keeps the connection but stops reading doesn't hold
    /// the writer (a blocking thread) and the export in memory for ever:
    /// past the stall deadline the writer gives up, and the answer ends with
    /// an error after the chunks already written, so the file is seen to be
    /// cut short.
    #[tokio::test(flavor = "multi_thread")]
    async fn gives_up_on_a_client_that_stops_reading() {
        let stall = Duration::from_millis(300);
        let mut rx = stream_export(sample_of(12), 1, stall).await;
        let mut file = rx.recv().await.unwrap().unwrap().to_vec();
        // The client stops reading, well past the deadline.
        tokio::time::sleep(stall * 4).await;
        let ended = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                match rx.recv().await {
                    Some(Ok(chunk)) => file.extend_from_slice(&chunk),
                    Some(Err(e)) => break Some(e),
                    None => break None,
                }
            }
        })
        .await
        .expect("the answer ends");
        let e = ended.expect("ends with an error");
        assert_eq!(e.kind(), io::ErrorKind::TimedOut);
        assert!(file.len() < serde_json::to_vec(&sample_of(12)).unwrap().len());
        // The writer is done: nothing more comes.
        assert!(rx.recv().await.is_none());
    }
}
