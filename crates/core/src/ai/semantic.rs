//! Semantic search: entries are embedded in the background with the
//! configured embeddings model; searches combine vector similarity with the
//! full-text index (reciprocal rank fusion), and "related entries" use the
//! entry's own vector.
//!
//! Vectors are unit-length f32 stored in SQLite and compared by a scan. That
//! is what a vector extension would do for a personal library too (an exact
//! nearest-neighbour search), without a native SQLite extension in the build.

use std::{cmp::Ordering, collections::HashMap, time::Duration};

use lumen_db::{
    ai::{EmbedCandidate, vector_from},
    entries::{EntryQuery, SearchScope},
};
use lumen_types::{AiTask, SemanticHit, SemanticStatus};

use super::Llm;
use crate::{
    Engine, EngineError, EngineResult,
    sanitize::{html_to_text, truncate},
    search::search_text,
};

/// Entries embedded per request.
const BATCH: usize = 32;
/// Rows read per page while scanning.
const PAGE: i64 = 2000;
/// Characters of each entry that are embedded.
const EMBED_CHARS: usize = 2000;
/// Rank constant of reciprocal rank fusion.
const RRF_K: f32 = 60.0;

fn invalid(m: impl Into<String>) -> EngineError {
    EngineError::Invalid(m.into())
}

fn normalize(mut v: Vec<f32>) -> Vec<f32> {
    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if n > 0.0 {
        for x in &mut v {
            *x /= n;
        }
    }
    v
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn embed_text(c: &EmbedCandidate) -> String {
    let body = c.content.as_deref().map(html_to_text).unwrap_or_default();
    let text = format!(
        "{}\n{}\n{}",
        c.title.as_deref().unwrap_or(""),
        c.description
            .as_deref()
            .map(html_to_text)
            .unwrap_or_default(),
        body
    );
    truncate(text.trim(), EMBED_CHARS)
}

/// Keep the `k` best (id, score) pairs.
fn top_k(scores: impl Iterator<Item = (i64, f32)>, k: usize) -> Vec<(i64, f32)> {
    let mut best: Vec<(i64, f32)> = Vec::with_capacity(k + 1);
    for (id, s) in scores {
        if best.len() < k || s > best.last().map_or(f32::MIN, |b| b.1) {
            let pos = best
                .binary_search_by(|b| s.partial_cmp(&b.1).unwrap_or(Ordering::Equal))
                .unwrap_or_else(|p| p);
            best.insert(pos, (id, s));
            best.truncate(k);
        }
    }
    best
}

/// Reciprocal rank fusion of ranked id lists.
pub fn fuse(lists: &[Vec<i64>]) -> Vec<(i64, f32)> {
    let mut score: HashMap<i64, f32> = HashMap::new();
    for list in lists {
        for (rank, id) in list.iter().enumerate() {
            *score.entry(*id).or_default() += 1.0 / (RRF_K + rank as f32 + 1.0);
        }
    }
    let mut out: Vec<(i64, f32)> = score.into_iter().collect();
    out.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(Ordering::Equal)
            .then(b.0.cmp(&a.0))
    });
    out
}

impl Engine {
    async fn embedder(&self, uid: i64) -> EngineResult<Llm> {
        self.llm_for(uid, AiTask::Embeddings).await
    }

    pub async fn semantic_status(&self, uid: i64) -> EngineResult<SemanticStatus> {
        let s = self.ai_settings(uid).await?;
        let model = s
            .models
            .for_task(AiTask::Embeddings)
            .map(|m| m.model.clone());
        let (indexed, total) = match &model {
            Some(m) => self.db().embedding_counts(uid, m).await?,
            None => (0, self.db().embedding_counts(uid, "").await?.1),
        };
        Ok(SemanticStatus {
            model,
            indexed,
            total,
        })
    }

    /// Embed one batch of entries; returns how many were embedded.
    pub async fn index_embeddings_once(&self, uid: i64) -> EngineResult<usize> {
        let llm = self.embedder(uid).await?;
        let todo = self
            .db()
            .entries_to_embed(uid, &llm.model, BATCH as i64)
            .await?;
        if todo.is_empty() {
            return Ok(0);
        }
        let texts: Vec<String> = todo.iter().map(embed_text).collect();
        let (vectors, usage) = llm.embed(&texts).await?;
        self.record_usage(&llm, "embeddings", usage).await;
        let rows: Vec<(i64, Vec<f32>)> = todo
            .iter()
            .zip(vectors)
            .map(|(c, v)| (c.id, normalize(v)))
            .collect();
        self.db().save_embeddings(&llm.model, &rows).await?;
        Ok(rows.len())
    }

    /// Keep the index up to date while semantic indexing is on.
    pub async fn run_semantic_index(self) {
        loop {
            for user in self.db().users().await.unwrap_or_default() {
                let on = self.ai_settings(user.id).await.is_ok_and(|s| {
                    s.semantic_index && s.models.for_task(AiTask::Embeddings).is_some()
                });
                if !on || user.disabled {
                    continue;
                }
                loop {
                    match self.index_embeddings_once(user.id).await {
                        Ok(0) => break,
                        Ok(_) => tokio::time::sleep(Duration::from_millis(500)).await,
                        Err(e) => {
                            tracing::info!(error = %e, "semantic indexing paused");
                            tokio::time::sleep(Duration::from_secs(300)).await;
                            break;
                        }
                    }
                }
            }
            tokio::time::sleep(Duration::from_secs(60)).await;
        }
    }

    /// The `k` entries in `scope` most similar to a vector.
    async fn nearest(
        &self,
        uid: i64,
        model: &str,
        scope: &SearchScope,
        q: &[f32],
        k: usize,
        skip: Option<i64>,
    ) -> EngineResult<Vec<(i64, f32)>> {
        let mut best: Vec<(i64, f32)> = vec![];
        let mut after = 0;
        loop {
            let page = self
                .db()
                .embeddings_page(uid, model, scope, after, PAGE)
                .await?;
            let Some(last) = page.last().map(|r| r.0) else {
                break;
            };
            after = last;
            let scored = page
                .iter()
                .filter(|(id, _)| Some(*id) != skip)
                .map(|(id, b)| (*id, dot(q, &vector_from(b))));
            best = top_k(best.into_iter().chain(scored), k);
            if (page.len() as i64) < PAGE {
                break;
            }
        }
        Ok(best)
    }

    /// Natural-language search: vector similarity fused with full-text rank,
    /// within the entries `scope` lists (see [`Engine::search_entries`]).
    /// `scope.limit` defaults to 30, at most 100.
    pub async fn semantic_search(
        &self,
        uid: i64,
        query: &str,
        scope: &EntryQuery,
    ) -> EngineResult<Vec<SemanticHit>> {
        let q = search_text(query)?;
        if q.is_empty() {
            return Err(invalid("type something to search for"));
        }
        let limit = scope.limit.unwrap_or(30).clamp(1, 100) as usize;
        let llm = self.embedder(uid).await?;
        let (mut v, usage) = llm.embed(&[q.to_string()]).await?;
        self.record_usage(&llm, "embeddings", usage).await;
        let qv = normalize(v.pop().unwrap_or_default());
        let within = self.search_scope(uid, scope, None).await?;
        let near = self
            .nearest(uid, &llm.model, &within, &qv, 50, None)
            .await?;
        let words = EntryQuery {
            limit: Some(50),
            ..scope.clone()
        };
        let fts: Vec<i64> = self
            .search_entries(uid, q, &words)
            .await
            .unwrap_or_default()
            .into_iter()
            .map(|h| h.entry.id)
            .collect();
        let sim: HashMap<i64, f32> = near.iter().copied().collect();
        let fused = fuse(&[near.iter().map(|x| x.0).collect(), fts]);
        let mut out = vec![];
        for (id, _) in fused.into_iter().take(limit) {
            if let Ok(e) = self.db().entry(id).await {
                out.push(SemanticHit {
                    entry: e.summary(),
                    score: sim.get(&id).copied().unwrap_or(0.0),
                });
            }
        }
        Ok(out)
    }

    /// Entries similar to an entry.
    pub async fn related_entries(
        &self,
        uid: i64,
        id: i64,
        limit: usize,
    ) -> EngineResult<Vec<SemanticHit>> {
        self.db().owns("entries", id, uid).await?;
        let llm = self.embedder(uid).await?;
        let v = match self.db().entry_embedding(id, &llm.model).await? {
            Some(v) => v,
            None => {
                let e = self.db().entry(id).await?;
                let c = EmbedCandidate {
                    id,
                    title: e.title.clone(),
                    description: e.description.clone(),
                    content: e.content_readable.clone().or(e.content_html.clone()),
                };
                let (mut v, usage) = llm.embed(&[embed_text(&c)]).await?;
                self.record_usage(&llm, "embeddings", usage).await;
                let v = normalize(v.pop().unwrap_or_default());
                self.db()
                    .save_embeddings(&llm.model, &[(id, v.clone())])
                    .await?;
                v
            }
        };
        let near = self
            .nearest(
                uid,
                &llm.model,
                &SearchScope::Library,
                &v,
                limit.clamp(1, 50),
                Some(id),
            )
            .await?;
        let mut out = vec![];
        for (eid, score) in near {
            if let Ok(e) = self.db().entry(eid).await {
                out.push(SemanticHit {
                    entry: e.summary(),
                    score,
                });
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranking_helpers() {
        let v = normalize(vec![3.0, 4.0]);
        assert!((v[0] - 0.6).abs() < 1e-6 && (dot(&v, &v) - 1.0).abs() < 1e-6);
        let best = top_k([(1, 0.1), (2, 0.9), (3, 0.5), (4, 0.7)].into_iter(), 2);
        assert_eq!(best, vec![(2, 0.9), (4, 0.7)]);
        // In both lists beats a single first place.
        let f = fuse(&[vec![1, 2, 3], vec![3, 4]]);
        assert_eq!(f[0].0, 3);
        assert_eq!(f.len(), 4);
    }
}
