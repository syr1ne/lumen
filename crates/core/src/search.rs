//! Full-text search within a list: the same narrowing as `GET /api/entries`
//! (a feed, folder, view, list, inbox, smart folder or Starred / Read later /
//! History), or the whole library when nothing narrows it.

use lumen_db::entries::{EntryQuery, SearchScope, to_fts_query};
use lumen_types::{MAX_SEARCH_CHARS, SearchHit};

use crate::{Engine, EngineError, EngineResult};

/// Newest smart-folder entries a search ranks (a smart folder page's most).
const SMART_SEARCH_LIMIT: i64 = 500;

/// Trimmed search text, refused when it's too long.
pub(crate) fn search_text(text: &str) -> EngineResult<&str> {
    let text = text.trim();
    if text.chars().count() > MAX_SEARCH_CHARS {
        return Err(EngineError::Invalid(format!(
            "search text is too long (at most {MAX_SEARCH_CHARS} characters)"
        )));
    }
    Ok(text)
}

impl Engine {
    /// The entries a search in `q` may return. Smart folders are evaluated
    /// by the rules engine, so they become their newest members (only those
    /// matching `text`, when given).
    pub(crate) async fn search_scope(
        &self,
        uid: i64,
        q: &EntryQuery,
        text: Option<&str>,
    ) -> EngineResult<SearchScope> {
        Ok(match q.smart_id {
            Some(id) => {
                let members = EntryQuery {
                    limit: Some(SMART_SEARCH_LIMIT),
                    ..Default::default()
                };
                let page = self.smart_page(uid, id, &members, text).await?;
                SearchScope::Among(page.entries.into_iter().map(|e| e.id).collect())
            }
            None if q.narrows() => SearchScope::Listing(q.clone()),
            None => SearchScope::Library,
        })
    }

    /// Full-text search, best match first, within the entries `q` lists (its
    /// paging and sort don't apply); the whole library when `q` doesn't
    /// narrow. `q.limit` defaults to 50, at most 200.
    pub async fn search_entries(
        &self,
        uid: i64,
        text: &str,
        q: &EntryQuery,
    ) -> EngineResult<Vec<SearchHit>> {
        let text = search_text(text)?;
        if to_fts_query(text).is_none() {
            return Ok(vec![]);
        }
        let scope = self.search_scope(uid, q, Some(text)).await?;
        Ok(self
            .db()
            .search_entries(uid, text, &scope, q.limit.unwrap_or(50))
            .await?)
    }
}
