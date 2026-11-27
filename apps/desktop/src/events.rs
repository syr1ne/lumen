//! Rust holds the server's live event stream (SSE) while signed in, so the
//! unread badge stays right with the window closed. Each event is re-emitted
//! to the page as `lumen://event`; after a reconnect the page gets a
//! `resync`, since events may have been missed.

use std::{sync::Arc, time::Duration};

use futures_util::StreamExt;
use tokio::sync::Notify;

use crate::connection::Connection;

/// One parsed SSE message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseMessage {
    pub event: String,
    pub data: String,
}

/// An incremental `text/event-stream` parser (comments and keep-alives are
/// skipped; multi-line `data:` fields are joined with newlines).
#[derive(Debug, Default)]
pub struct SseParser {
    buffer: String,
    event: String,
    data: Vec<String>,
}

impl SseParser {
    pub fn push(&mut self, chunk: &str) -> Vec<SseMessage> {
        self.buffer.push_str(chunk);
        let mut out = Vec::new();
        while let Some(end) = self.buffer.find('\n') {
            let line: String = self.buffer.drain(..=end).collect();
            let line = line.trim_end_matches(['\n', '\r']);
            if line.is_empty() {
                if !self.data.is_empty() {
                    out.push(SseMessage {
                        event: if self.event.is_empty() {
                            "message".into()
                        } else {
                            std::mem::take(&mut self.event)
                        },
                        data: self.data.join("\n"),
                    });
                }
                self.event.clear();
                self.data.clear();
                continue;
            }
            if line.starts_with(':') {
                continue;
            }
            let (field, value) = line.split_once(':').unwrap_or((line, ""));
            let value = value.strip_prefix(' ').unwrap_or(value);
            match field {
                "event" => self.event = value.to_owned(),
                "data" => self.data.push(value.to_owned()),
                _ => {}
            }
        }
        // A server that never sends newlines can't grow this without bound.
        if self.buffer.len() > 1 << 20 {
            self.buffer.clear();
        }
        out
    }
}

/// Does this event change unread counts?
pub fn affects_unread(event: &str) -> bool {
    matches!(
        event,
        "entries_added" | "entries_changed" | "entries_bulk_changed" | "library_changed" | "resync"
    )
}

/// What the stream loop needs from the app (the Tauri side implements it;
/// tests use a recorder).
pub trait Sink: Send + Sync + 'static {
    /// Forward one event (its JSON) to the page.
    fn event(&self, json: &str);
    /// The total unread count changed.
    fn unread(&self, total: u32);
    /// The token stopped working: show sign-in.
    fn signed_out(&self);
}

/// Runs until `stop` is notified (use `notify_one`, which is kept if the loop
/// isn't waiting at that moment) or the token stops working. Reconnects with
/// backoff (1 s doubling to 60 s).
pub async fn run(conn: Arc<Connection>, sink: Arc<dyn Sink>, stop: Arc<Notify>) {
    let mut backoff = Duration::from_secs(1);
    let mut first = true;
    loop {
        // The badge is right from the start, and after every reconnect.
        refresh_unread(&conn, sink.as_ref()).await;
        if !conn.signed_in().await {
            sink.signed_out();
            return;
        }
        let opened = tokio::select! {
            r = conn.open_events() => r,
            () = stop.notified() => return,
        };
        match opened {
            Ok(resp) => {
                tracing::debug!("event stream open");
                backoff = Duration::from_secs(1);
                if !first {
                    sink.event(r#"{"type":"resync"}"#);
                }
                first = false;
                let mut parser = SseParser::default();
                let mut stream = resp.bytes_stream();
                let mut pending_unread = false;
                loop {
                    let next = tokio::select! {
                        chunk = stream.next() => chunk,
                        () = stop.notified() => return,
                        // Coalesce bursts: count once things go quiet.
                        () = tokio::time::sleep(Duration::from_millis(700)), if pending_unread => {
                            pending_unread = false;
                            refresh_unread(&conn, sink.as_ref()).await;
                            continue;
                        }
                    };
                    let Some(Ok(bytes)) = next else { break };
                    for msg in parser.push(&String::from_utf8_lossy(&bytes)) {
                        tracing::debug!(event = %msg.event, "live event");
                        sink.event(&msg.data);
                        pending_unread |= affects_unread(&msg.event);
                    }
                }
            }
            Err(e) => {
                if !conn.signed_in().await {
                    sink.signed_out();
                    return;
                }
                tracing::info!(error = %e, retry_in = ?backoff, "event stream unavailable");
            }
        }
        tokio::select! {
            () = tokio::time::sleep(backoff) => {}
            () = stop.notified() => return,
        }
        backoff = (backoff * 2).min(Duration::from_secs(60));
    }
}

async fn refresh_unread(conn: &Connection, sink: &dyn Sink) {
    match conn.unread_total().await {
        Ok(n) => sink.unread(n),
        Err(e) => tracing::debug!(error = %e, "couldn't count unread entries"),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use serde_json::json;
    use wiremock::{
        Mock, MockServer, ResponseTemplate,
        matchers::{header, path},
    };

    use super::*;
    use crate::{
        connection::{http_client, origin},
        keychain::{MemoryStore, TokenStore},
    };

    #[test]
    fn parses_chunked_streams() {
        let mut p = SseParser::default();
        assert!(
            p.push(": keep-alive\n\nevent: entries_added\nda")
                .is_empty()
        );
        let got = p.push("ta: {\"type\":\"entries_added\"}\r\n\r\nevent: x\ndata: a\ndata: b\n\n");
        assert_eq!(
            got,
            vec![
                SseMessage {
                    event: "entries_added".into(),
                    data: r#"{"type":"entries_added"}"#.into()
                },
                SseMessage {
                    event: "x".into(),
                    data: "a\nb".into()
                },
            ]
        );
    }

    #[derive(Default)]
    struct Recorder {
        events: Mutex<Vec<String>>,
        unread: Mutex<Vec<u32>>,
        signed_out: Mutex<bool>,
    }

    impl Sink for Recorder {
        fn event(&self, json: &str) {
            self.events.lock().unwrap().push(json.to_owned());
        }
        fn unread(&self, total: u32) {
            self.unread.lock().unwrap().push(total);
        }
        fn signed_out(&self) {
            *self.signed_out.lock().unwrap() = true;
        }
    }

    #[tokio::test]
    async fn forwards_events_and_counts_unread() {
        let server = MockServer::start().await;
        Mock::given(path("/api/v1/library"))
            .and(header("authorization", "Bearer lmn_t"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"folders": [], "subscriptions": [{"unread_count": 5}]})),
            )
            .mount(&server)
            .await;
        Mock::given(path("/api/v1/events"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string(
                        "event: entries_added\ndata: {\"type\":\"entries_added\",\"feed_id\":1,\"count\":2}\n\n",
                    ),
            )
            .mount(&server)
            .await;
        let base = url::Url::parse(&format!("{}/", server.uri())).unwrap();
        let store = Arc::new(MemoryStore::default());
        store.set(&origin(&base), "lmn_t").unwrap();
        let conn = Arc::new(Connection::new(base, http_client(), store));
        let rec = Arc::new(Recorder::default());
        let stop = Arc::new(Notify::new());
        let task = tokio::spawn(run(conn, rec.clone(), stop.clone()));
        tokio::time::sleep(Duration::from_millis(1500)).await;
        stop.notify_one();
        let _ = tokio::time::timeout(Duration::from_secs(5), task).await;
        let events = rec.events.lock().unwrap().clone();
        assert!(events[0].contains("entries_added"), "{events:?}");
        // The mock closes the stream; the reconnect sends a resync.
        assert!(events.iter().any(|e| e.contains("resync")), "{events:?}");
        assert!(rec.unread.lock().unwrap().contains(&5));
    }

    #[tokio::test]
    async fn stops_when_the_token_is_revoked() {
        let server = MockServer::start().await;
        Mock::given(path("/api/v1/library"))
            .respond_with(ResponseTemplate::new(401))
            .mount(&server)
            .await;
        let base = url::Url::parse(&format!("{}/", server.uri())).unwrap();
        let store = Arc::new(MemoryStore::default());
        store.set(&origin(&base), "lmn_t").unwrap();
        let conn = Arc::new(Connection::new(base, http_client(), store));
        let rec = Arc::new(Recorder::default());
        tokio::time::timeout(
            Duration::from_secs(5),
            run(conn, rec.clone(), Arc::new(Notify::new())),
        )
        .await
        .expect("the loop ends by itself");
        assert!(*rec.signed_out.lock().unwrap());
    }
}
