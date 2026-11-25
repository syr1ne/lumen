//! Full-text ("readability") extraction: fetch the original page, keep the
//! article body, sanitise it, and cache it on the entry.

use lumen_db::{Entry, Feed, now_ms};
use serde::{Deserialize, Serialize};

use crate::{
    Engine, EngineError, EngineResult,
    fetch::{FetchOutcome, fetch},
    sanitize::sanitize_html,
};

pub const FULL_TEXT: &str = "full_text";

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct FullTextJob {
    pub entry_id: i64,
}

/// Run readability over `html` (CPU-bound; call from a blocking task).
pub fn extract(html: &str, url: &str) -> Option<String> {
    let mut r = dom_smoothie::Readability::new(html, Some(url), None).ok()?;
    let article = r.parse().ok()?;
    let content = article.content.to_string();
    // Very short results usually mean extraction failed (paywall, app shell…).
    (article.length >= 140).then_some(content)
}

impl Engine {
    /// Is full-text extraction switched on for this feed (own setting or
    /// inherited from its folders)?
    pub async fn full_text_enabled(&self, feed: &Feed) -> EngineResult<bool> {
        if let Some(v) = feed.settings.full_text {
            return Ok(v);
        }
        Ok(match feed.folder_id {
            Some(fid) => self
                .db()
                .effective_folder_settings(fid)
                .await?
                .full_text
                .unwrap_or(false),
            None => false,
        })
    }

    pub(crate) async fn enqueue_full_text(&self, entry_ids: &[i64]) -> EngineResult<()> {
        for id in entry_ids {
            self.db()
                .enqueue_job(
                    FULL_TEXT,
                    Some(&id.to_string()),
                    &FullTextJob { entry_id: *id },
                    now_ms(),
                )
                .await?;
        }
        self.0.jobs_wake.notify_one();
        Ok(())
    }

    /// Extract and store the full text of an entry. Returns the updated entry.
    pub async fn extract_full_text(&self, entry_id: i64) -> EngineResult<Entry> {
        let entry = self.db().entry(entry_id).await?;
        let Some(url) = entry.url.clone() else {
            return Err(EngineError::Invalid(
                "this entry has no link to fetch".into(),
            ));
        };
        let (settings, client) = self.client().await?;
        let _permit = self
            .host_semaphore(&url, settings.per_host_concurrency)
            .acquire_owned()
            .await;
        let FetchOutcome::Fetched(page) = fetch(&client, &url, None, None).await? else {
            return Err(EngineError::Invalid(
                "the page answered 304 to a plain request".into(),
            ));
        };
        let final_url = page.final_url.clone();
        let html = String::from_utf8_lossy(&page.body).into_owned();
        let extracted = tokio::task::spawn_blocking(move || {
            extract(&html, &final_url)
                .map(|c| sanitize_html(&c, url::Url::parse(&final_url).ok().as_ref()))
        })
        .await
        .map_err(|e| EngineError::Other(e.into()))?;
        let Some(clean) = extracted else {
            return Err(EngineError::Invalid(
                "couldn't find the article text on that page".into(),
            ));
        };
        self.db().set_readable_content(entry_id, &clean).await?;
        Ok(self.db().entry(entry_id).await?)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn extracts_article_body() {
        let para = "Lumen keeps the article and drops the chrome around it. ".repeat(12);
        let html = format!(
            "<html><head><title>T</title></head><body><nav>Home About Contact</nav>\
             <article><h1>Title</h1><p>{para}</p><p>{para}</p></article><footer>© site</footer></body></html>"
        );
        let out = super::extract(&html, "https://example.com/post").unwrap();
        assert!(out.contains("drops the chrome"));
        assert!(!out.contains("Contact"));
        assert!(super::extract("<html><body>tiny</body></html>", "https://example.com/").is_none());
    }
}
