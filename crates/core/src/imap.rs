//! Email inboxes: poll a mailbox over IMAP and turn new messages into inbox
//! entries (newsletters). Messages are fetched by UID, so each is read once;
//! the first check only takes the most recent few.

use std::{sync::Arc, time::Duration};

use futures::{StreamExt, TryStreamExt};
use lumen_db::collections::ImapJob;
use lumen_types::{DateValue, ImapConfig, ImapInput, Inbox, InboxItem};
use mail_parser::MessageParser;
use tokio::net::TcpStream;

use crate::{Engine, EngineError, EngineResult};

/// How often mailboxes are checked.
pub const POLL_EVERY: Duration = Duration::from_secs(5 * 60);
/// Messages taken on the first check of a mailbox.
const FIRST_CHECK: u32 = 20;
/// Messages taken per check at most.
const MAX_PER_CHECK: usize = 100;
const TIMEOUT: Duration = Duration::from_secs(60);

fn invalid(m: impl Into<String>) -> EngineError {
    EngineError::Invalid(m.into())
}

/// Turn a raw email into an inbox item.
pub fn email_to_item(raw: &[u8], uid_validity: u32, uid: u32) -> Option<InboxItem> {
    let msg = MessageParser::default().parse(raw)?;
    let title = msg
        .subject()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let from = msg.from().and_then(|a| a.first());
    let author = from.and_then(|a| {
        a.name()
            .map(|n| n.to_string())
            .or_else(|| a.address().map(|x| x.to_string()))
    });
    let content = msg
        .body_html(0)
        .map(|h| h.into_owned())
        .or_else(|| msg.body_text(0).map(|t| t.into_owned()));
    let guid = msg
        .message_id()
        .map(|id| format!("email:{id}"))
        .unwrap_or_else(|| format!("email:{uid_validity}:{uid}"));
    // A "view in browser" link often comes as List-Archive / List-Post; keep it simple.
    let url = msg
        .header("List-Archive")
        .and_then(|h| h.as_text())
        .and_then(|t| {
            t.trim_matches(['<', '>'])
                .split('>')
                .next()
                .map(String::from)
        })
        .filter(|u| u.starts_with("http"));
    Some(InboxItem {
        guid: Some(guid),
        title,
        url,
        content,
        description: None,
        author,
        published_at: msg
            .date()
            .map(|d| DateValue::Millis(d.to_timestamp() * 1000)),
        media: vec![],
    })
}

fn tls_config() -> Result<Arc<tokio_rustls::rustls::ClientConfig>, String> {
    use rustls_platform_verifier::ConfigVerifierExt;
    tokio_rustls::rustls::ClientConfig::with_platform_verifier()
        .map(Arc::new)
        .map_err(|e| format!("couldn't load the system's certificates: {e}"))
}

fn validate(c: &ImapConfig) -> EngineResult<()> {
    if c.host.trim().is_empty() || c.username.trim().is_empty() {
        return Err(invalid("enter the mail server and the username"));
    }
    if c.host.contains(['/', ':', ' ']) {
        return Err(invalid("enter only the server name, e.g. imap.example.com"));
    }
    let local = matches!(c.host.trim(), "localhost" | "127.0.0.1" | "::1");
    if !c.tls && !local {
        return Err(invalid(
            "plain (unencrypted) IMAP is only allowed to localhost; turn on TLS",
        ));
    }
    Ok(())
}

/// The work of one check, generic over the connection.
async fn check_session<S>(
    stream: S,
    job: &ImapJob,
    password: &str,
) -> Result<(u32, Option<u32>, Vec<InboxItem>), String>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + std::fmt::Debug + Send,
{
    let mut client = async_imap::Client::new(stream);
    client
        .read_response()
        .await
        .map_err(|e| format!("no greeting from the server: {e}"))?;
    let mut session = client
        .login(job.config.username.trim(), password)
        .await
        .map_err(|(e, _)| format!("login failed: {e}"))?;
    let folder = if job.config.folder.trim().is_empty() {
        "INBOX"
    } else {
        job.config.folder.trim()
    };
    let mailbox = session
        .select(folder)
        .await
        .map_err(|e| format!("couldn't open “{folder}”: {e}"))?;
    let validity = mailbox.uid_validity.unwrap_or(0);
    // A new UIDVALIDITY means the old UIDs mean nothing: start over.
    let last = match (job.uid_validity, job.last_uid) {
        (Some(v), Some(u)) if v == validity => Some(u),
        _ => None,
    };
    let range = match last {
        Some(u) => format!("{}:*", u + 1),
        None => {
            let next = mailbox.uid_next.unwrap_or(1);
            format!("{}:*", next.saturating_sub(FIRST_CHECK).max(1))
        }
    };
    let mut uids: Vec<u32> = session
        .uid_search(format!("UID {range}"))
        .await
        .map_err(|e| format!("search failed: {e}"))?
        .into_iter()
        // `n:*` always includes the newest message, even if it's old.
        .filter(|u| last.is_none_or(|l| *u > l))
        .collect();
    uids.sort_unstable();
    if uids.len() > MAX_PER_CHECK {
        uids.drain(..uids.len() - MAX_PER_CHECK);
    }
    let mut items = vec![];
    let mut newest = last;
    if !uids.is_empty() {
        let set = uids
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(",");
        let query = if job.config.mark_seen {
            "(UID BODY[])"
        } else {
            "(UID BODY.PEEK[])"
        };
        let fetched: Vec<_> = session
            .uid_fetch(set, query)
            .await
            .map_err(|e| format!("fetch failed: {e}"))?
            .try_collect()
            .await
            .map_err(|e| format!("fetch failed: {e}"))?;
        for m in fetched {
            let Some(uid) = m.uid else { continue };
            newest = Some(newest.map_or(uid, |n| n.max(uid)));
            if let Some(item) = m.body().and_then(|b| email_to_item(b, validity, uid)) {
                items.push(item);
            }
        }
    }
    let _ = session.logout().await;
    Ok((validity, newest, items))
}

impl Engine {
    pub async fn set_inbox_imap(&self, id: i64, input: &ImapInput) -> EngineResult<Inbox> {
        if let Some(c) = &input.imap {
            validate(c)?;
        }
        let enc = input
            .password
            .as_deref()
            .filter(|p| !p.is_empty())
            .map(|p| self.seal(p));
        Ok(self
            .db()
            .set_inbox_imap(id, input.imap.as_ref(), enc)
            .await?)
    }

    async fn check_mailbox(&self, job: &ImapJob) -> Result<usize, String> {
        let password = job
            .password_enc
            .as_deref()
            .and_then(|b| self.unseal(b))
            .ok_or("no password saved for this mailbox")?;
        let addr = (job.config.host.trim(), job.config.port);
        let targets = crate::net::resolve_host(addr.0, addr.1).await?;
        let tcp = tokio::time::timeout(TIMEOUT, TcpStream::connect(&targets[..]))
            .await
            .map_err(|_| "the mail server didn't answer in time".to_string())?
            .map_err(|e| format!("couldn't connect to {}:{}: {e}", addr.0, addr.1))?;
        let work = async {
            if job.config.tls {
                let name =
                    tokio_rustls::rustls::pki_types::ServerName::try_from(addr.0.to_string())
                        .map_err(|_| "invalid server name".to_string())?;
                let tls = tokio_rustls::TlsConnector::from(tls_config()?)
                    .connect(name, tcp)
                    .await
                    .map_err(|e| format!("TLS failed: {e}"))?;
                check_session(tls, job, &password).await
            } else {
                check_session(tcp, job, &password).await
            }
        };
        let (validity, newest, items) = tokio::time::timeout(TIMEOUT, work)
            .await
            .map_err(|_| "the mail server took too long".to_string())??;
        let mut added = 0;
        for chunk in items.chunks(50) {
            added += self
                .store_inbox_items(&job.inbox, chunk)
                .await
                .map_err(|e| e.to_string())?
                .len();
        }
        self.db()
            .record_imap(job.inbox.id, Some(validity), newest, None)
            .await
            .map_err(|e| e.to_string())?;
        Ok(added)
    }

    /// Check one inbox's mailbox now; returns how many entries were added.
    pub async fn check_inbox_mail(&self, id: i64) -> EngineResult<usize> {
        let job = self
            .db()
            .imap_jobs()
            .await?
            .into_iter()
            .find(|j| j.inbox.id == id)
            .ok_or_else(|| invalid("this inbox has no mailbox set up"))?;
        match self.check_mailbox(&job).await {
            Ok(n) => Ok(n),
            Err(e) => {
                self.db().record_imap(id, None, None, Some(&e)).await?;
                Err(invalid(e))
            }
        }
    }

    /// Poll every configured mailbox, forever.
    pub async fn run_imap(self) {
        loop {
            match self.db().imap_jobs().await {
                Ok(jobs) => {
                    futures::stream::iter(jobs)
                        .for_each_concurrent(4, |job| {
                            let engine = self.clone();
                            async move {
                                if let Err(e) = engine.check_mailbox(&job).await {
                                    tracing::info!(inbox = %job.inbox.handle, error = %e, "mailbox check failed");
                                    let _ = engine.db().record_imap(job.inbox.id, None, None, Some(&e)).await;
                                }
                            }
                        })
                        .await;
                }
                Err(e) => tracing::warn!(error = %e, "could not load mailboxes"),
            }
            tokio::time::sleep(POLL_EVERY).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_newsletter_emails() {
        let raw = b"From: Weekly Rust <news@rust.test>\r\nTo: me@example.com\r\nSubject: =?UTF-8?Q?Issue_42_=E2=80=94_async?=\r\nMessage-ID: <abc@rust.test>\r\nDate: Tue, 3 Feb 2026 09:00:00 +0000\r\nMIME-Version: 1.0\r\nContent-Type: multipart/alternative; boundary=x\r\n\r\n--x\r\nContent-Type: text/plain\r\n\r\nPlain\r\n--x\r\nContent-Type: text/html\r\n\r\n<p>Hello <b>crabs</b></p>\r\n--x--\r\n";
        let item = email_to_item(raw, 7, 3).unwrap();
        assert_eq!(item.title.as_deref(), Some("Issue 42 — async"));
        assert_eq!(item.author.as_deref(), Some("Weekly Rust"));
        assert_eq!(item.guid.as_deref(), Some("email:abc@rust.test"));
        assert!(item.content.unwrap().contains("<b>crabs</b>"));
        assert_eq!(
            item.published_at,
            Some(DateValue::Millis(1_770_109_200_000))
        );
        // No Message-ID: UIDVALIDITY + UID keep it unique.
        let bare = email_to_item(b"Subject: hi\r\n\r\nbody", 7, 3).unwrap();
        assert_eq!(bare.guid.as_deref(), Some("email:7:3"));
    }

    #[test]
    fn config_validation() {
        let ok = ImapConfig {
            host: "imap.example.com".into(),
            username: "me".into(),
            ..Default::default()
        };
        assert!(validate(&ok).is_ok());
        assert!(
            validate(&ImapConfig {
                tls: false,
                ..ok.clone()
            })
            .is_err(),
            "plain IMAP to a remote host"
        );
        assert!(
            validate(&ImapConfig {
                tls: false,
                host: "localhost".into(),
                ..ok.clone()
            })
            .is_ok()
        );
        assert!(
            validate(&ImapConfig {
                host: "imap.example.com:993".into(),
                ..ok
            })
            .is_err()
        );
    }
}
