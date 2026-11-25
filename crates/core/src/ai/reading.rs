//! AI while reading: entry summaries, translation (lists and full articles,
//! bilingual or translation-only), relevance ranking, and the rule
//! operations that summarise or translate new entries in the background.

use std::collections::HashMap;

use lumen_db::{Entry, NewEntry, ai::TranslateFields, now_ms};
use lumen_types::{AiSummary, AiTask, EntryTranslation, SummaryRequest, TranslateRequest};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{base_language, detect_language, language_name, markdown_html};
use crate::{
    Engine, EngineError, EngineResult,
    sanitize::{html_to_text, sanitize_html, truncate},
};

pub const SUMMARY_JOB: &str = "ai_summary";
pub const TRANSLATE_JOB: &str = "ai_translate";

/// Characters of article text sent for a summary at most. Long enough for
/// nearly every article; the prompt says when it was cut.
const SUMMARY_INPUT_MAX: usize = 120_000;
/// Characters of HTML per translation request.
const CHUNK_CHARS: usize = 6_000;
/// List entries translated per request.
const LIST_BATCH: usize = 20;

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct AiJob {
    pub entry_id: i64,
    #[serde(default)]
    pub language: String,
}

fn invalid(m: impl Into<String>) -> EngineError {
    EngineError::Invalid(m.into())
}

fn hash(parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p.as_bytes());
        h.update([0]);
    }
    hex::encode(&h.finalize()[..12])
}

/// The article as plain text.
pub fn entry_text(e: &Entry) -> String {
    let html = e
        .content_readable
        .as_deref()
        .or(e.content_html.as_deref())
        .or(e.description.as_deref())
        .unwrap_or("");
    html_to_text(html)
}

/// Fill in the language of entries the feed didn't label.
pub fn fill_languages(entries: &mut [NewEntry]) {
    for e in entries {
        if e.language.as_deref().is_some_and(|l| !l.trim().is_empty()) {
            continue;
        }
        let text = format!(
            "{} {}",
            e.title.as_deref().unwrap_or(""),
            e.description.as_deref().unwrap_or("")
        );
        let sample = if text.trim().chars().count() < 40 {
            let body = e
                .content_html
                .as_deref()
                .map(html_to_text)
                .unwrap_or_default();
            format!("{text} {}", truncate(&body, 600))
        } else {
            text
        };
        e.language = detect_language(sample.trim()).map(String::from);
    }
}

/// The language an entry is written in.
fn entry_language(e: &Entry) -> Option<String> {
    if let Some(l) = e.language.as_deref().filter(|l| !l.trim().is_empty()) {
        return Some(base_language(l));
    }
    let sample = format!(
        "{} {}",
        e.title.as_deref().unwrap_or(""),
        e.description.as_deref().unwrap_or("")
    );
    let sample = if sample.trim().chars().count() < 40 {
        truncate(&entry_text(e), 600)
    } else {
        sample
    };
    detect_language(sample.trim()).map(String::from)
}

/// Strip a Markdown code fence around a model answer.
fn unfence(s: &str) -> &str {
    let t = s.trim();
    let Some(rest) = t.strip_prefix("```") else {
        return t;
    };
    let rest = rest.split_once('\n').map_or(rest, |(_, r)| r);
    rest.strip_suffix("```").unwrap_or(rest).trim()
}

/// Top-level blocks of an HTML fragment (outer HTML each).
fn html_blocks(html: &str) -> Vec<String> {
    let frag = scraper::Html::parse_fragment(html);
    let root = frag.root_element();
    let mut out = vec![];
    let mut text_run = String::new();
    for child in root.children() {
        if let Some(el) = scraper::ElementRef::wrap(child) {
            let inline = matches!(
                el.value().name(),
                "a" | "b"
                    | "strong"
                    | "i"
                    | "em"
                    | "span"
                    | "code"
                    | "small"
                    | "sub"
                    | "sup"
                    | "mark"
                    | "u"
                    | "s"
                    | "abbr"
                    | "time"
                    | "br"
            );
            if inline {
                text_run.push_str(&el.html());
                continue;
            }
            if !text_run.trim().is_empty() {
                out.push(format!("<p>{}</p>", text_run.trim()));
            }
            text_run.clear();
            out.push(el.html());
        } else if let Some(t) = child.value().as_text() {
            text_run.push_str(&escape_text(t));
        }
    }
    if !text_run.trim().is_empty() {
        out.push(format!("<p>{}</p>", text_run.trim()));
    }
    out
}

fn escape_text(t: &str) -> String {
    t.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Whether a block has words worth translating.
fn translatable(block: &str) -> bool {
    let lower = block.trim_start().to_ascii_lowercase();
    if lower.starts_with("<pre") || lower.starts_with("<script") || lower.starts_with("<style") {
        return false;
    }
    html_to_text(block).chars().any(char::is_alphabetic)
}

/// Pull `<lumen-b i="n">…</lumen-b>` blocks out of a model answer.
fn parse_marked(answer: &str) -> HashMap<usize, String> {
    let frag = scraper::Html::parse_fragment(unfence(answer));
    let sel = scraper::Selector::parse("lumen-b").expect("valid selector");
    frag.select(&sel)
        .filter_map(|el| {
            let i = el.value().attr("i")?.parse().ok()?;
            Some((i, el.inner_html()))
        })
        .collect()
}

#[derive(Deserialize)]
struct ListItem {
    id: i64,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    description: Option<String>,
}

impl Engine {
    /// Whether auto-summary / auto-translate apply to an entry (feed setting,
    /// else the nearest folder, else the global setting).
    async fn auto_flags(&self, uid: i64, e: &Entry) -> EngineResult<(bool, bool)> {
        let s = self.ai_settings(uid).await?;
        let (mut summary, mut translate) = (s.auto_summary, s.auto_translate);
        if let Some(fid) = e.feed_id
            && let Ok(feed) = self.db().feed(fid).await
        {
            let folder = match feed.folder_id {
                Some(f) => self.db().effective_folder_settings(f).await?,
                None => Default::default(),
            };
            summary = feed
                .settings
                .auto_summary
                .or(folder.auto_summary)
                .unwrap_or(summary);
            translate = feed
                .settings
                .auto_translate
                .or(folder.auto_translate)
                .unwrap_or(translate);
        }
        Ok((summary, translate))
    }

    async fn output_language(&self, uid: i64, requested: &str) -> EngineResult<String> {
        if !requested.trim().is_empty() {
            return Ok(requested.trim().to_string());
        }
        let s = self.ai_settings(uid).await?;
        Ok(if s.output_language.trim().is_empty() {
            "en".into()
        } else {
            s.output_language
        })
    }

    /// Summarise an entry (cached per language and content). With `auto`,
    /// only a cached summary is returned unless auto-summary is on for it.
    pub async fn summarize_entry(
        &self,
        uid: i64,
        id: i64,
        req: &SummaryRequest,
        auto: bool,
    ) -> EngineResult<Option<AiSummary>> {
        self.db().owns("entries", id, uid).await?;
        let e = self.db().entry(id).await?;
        let language = self.output_language(uid, &req.language).await?;
        let text = entry_text(&e);
        let title = e.title.clone().unwrap_or_default();
        let content_hash = hash(&[&title, &text]);
        if !req.refresh
            && let Some(c) = self.db().ai_summary(id, &language).await?
            && c.content_hash == content_hash
        {
            return Ok(Some(c.summary));
        }
        if auto && !self.auto_flags(uid, &e).await?.0 {
            return Ok(None);
        }
        if text.chars().count() < 80 {
            return Err(invalid("this entry is too short to summarise"));
        }
        let llm = self.llm_for(uid, AiTask::Summary).await?;
        let cut = text.chars().count() > SUMMARY_INPUT_MAX;
        let body = if cut {
            text.chars().take(SUMMARY_INPUT_MAX).collect::<String>()
        } else {
            text
        };
        let system = format!(
            "{}\n\nSummarise the article the user sends. Write in {}. Give the gist in 2–4 \
             sentences, or up to 5 short bullet points if the article is a list of separate \
             items. Plain Markdown, no heading, no preamble such as “This article…”.",
            self.base_system_prompt(uid).await,
            language_name(&language)
        );
        let user = format!(
            "Title: {title}\n\n{body}{}",
            if cut {
                "\n\n[The article continues; only the first part is shown.]"
            } else {
                ""
            }
        );
        let reply = llm.complete(&system, &user, 4096).await?;
        self.record_usage(&llm, "summary", reply.usage).await;
        let md = reply.text.trim();
        if md.is_empty() {
            return Err(invalid("the model returned an empty summary"));
        }
        let summary = AiSummary {
            entry_id: id,
            language,
            html: markdown_html(md),
            model: reply.model,
            created_at: now_ms(),
        };
        self.db().save_ai_summary(&summary, &content_hash).await?;
        // Keep the summary searchable.
        self.db().set_entry_ai_summary(id, md).await?;
        Ok(Some(summary))
    }

    /// Translate entries (cached). With `auto`, entries where auto-translate
    /// is off only get cached results.
    pub async fn translate_entries(
        &self,
        uid: i64,
        req: &TranslateRequest,
        auto: bool,
    ) -> EngineResult<Vec<EntryTranslation>> {
        let language = self.output_language(uid, &req.language).await?;
        let owned: std::collections::HashSet<i64> = self
            .db()
            .owned_ids("entries", &req.entry_ids, uid)
            .await?
            .into_iter()
            .collect();
        let target = base_language(&language);
        let mut out = vec![];
        let mut todo = vec![];
        for id in req.entry_ids.iter().filter(|i| owned.contains(i)).take(100) {
            let Ok(e) = self.db().entry(*id).await else {
                continue;
            };
            let h = match req.fields {
                TranslateFields::Summary => hash(&[
                    e.title.as_deref().unwrap_or(""),
                    e.description.as_deref().unwrap_or(""),
                ]),
                TranslateFields::Content => hash(&[
                    e.title.as_deref().unwrap_or(""),
                    e.content_readable
                        .as_deref()
                        .or(e.content_html.as_deref())
                        .unwrap_or(""),
                ]),
            };
            if let Some(c) = self
                .db()
                .ai_translation(e.id, &language, req.fields)
                .await?
                && c.content_hash == h
            {
                out.push(c.translation);
                continue;
            }
            if entry_language(&e).is_some_and(|l| l == target) {
                let t = EntryTranslation {
                    entry_id: e.id,
                    language: language.clone(),
                    same_language: true,
                    ..Default::default()
                };
                self.db().save_ai_translation(&t, req.fields, &h).await?;
                out.push(t);
                continue;
            }
            if auto && !self.auto_flags(uid, &e).await?.1 {
                continue;
            }
            todo.push((e, h));
        }
        if todo.is_empty() {
            return Ok(out);
        }
        let llm = self.llm_for(uid, AiTask::Translation).await?;
        match req.fields {
            TranslateFields::Summary => {
                for batch in todo.chunks(LIST_BATCH) {
                    let done = self.translate_list(&llm, &language, batch).await?;
                    for (t, h) in done {
                        self.db().save_ai_translation(&t, req.fields, &h).await?;
                        out.push(t);
                    }
                }
            }
            TranslateFields::Content => {
                for (e, h) in todo.iter().take(5) {
                    let t = self.translate_article(&llm, &language, e).await?;
                    self.db().save_ai_translation(&t, req.fields, h).await?;
                    out.push(t);
                }
            }
        }
        Ok(out)
    }

    async fn translate_list(
        &self,
        llm: &super::Llm,
        language: &str,
        batch: &[(Entry, String)],
    ) -> EngineResult<Vec<(EntryTranslation, String)>> {
        let items: Vec<serde_json::Value> = batch
            .iter()
            .map(|(e, _)| {
                serde_json::json!({
                    "id": e.id,
                    "title": e.title.as_deref().unwrap_or(""),
                    "description": truncate(e.description.as_deref().unwrap_or(""), 400),
                })
            })
            .collect();
        let system = format!(
            "Translate the `title` and `description` of each item into {}. Keep names, \
             product names and code as they are. Answer with only a JSON array of objects \
             with the same `id`, `title` and `description` keys, in the same order.",
            language_name(language)
        );
        let reply = llm
            .complete(
                &system,
                &serde_json::to_string(&items).unwrap_or_default(),
                16_000,
            )
            .await?;
        self.record_usage(llm, "translation", reply.usage).await;
        let parsed: Vec<ListItem> = serde_json::from_str(unfence(&reply.text))
            .map_err(|_| invalid("the model's translation wasn't valid JSON; try again"))?;
        let by_id: HashMap<i64, ListItem> = parsed.into_iter().map(|i| (i.id, i)).collect();
        Ok(batch
            .iter()
            .filter_map(|(e, h)| {
                let item = by_id.get(&e.id)?;
                let clean = |s: &Option<String>| {
                    s.as_deref()
                        .map(|t| html_to_text(t).trim().to_string())
                        .filter(|t| !t.is_empty())
                };
                Some((
                    EntryTranslation {
                        entry_id: e.id,
                        language: language.to_string(),
                        title: clean(&item.title).filter(|_| e.title.is_some()),
                        description: clean(&item.description).filter(|_| e.description.is_some()),
                        content: None,
                        bilingual: None,
                        same_language: false,
                    },
                    h.clone(),
                ))
            })
            .collect())
    }

    async fn translate_article(
        &self,
        llm: &super::Llm,
        language: &str,
        e: &Entry,
    ) -> EngineResult<EntryTranslation> {
        let html = e
            .content_readable
            .as_deref()
            .or(e.content_html.as_deref())
            .unwrap_or("");
        let blocks = html_blocks(html);
        let base = e.url.as_deref().and_then(|u| url::Url::parse(u).ok());
        // Title goes first, as block "t".
        let mut translated: HashMap<usize, String> = HashMap::new();
        let mut chunks: Vec<Vec<usize>> = vec![];
        let mut size = 0;
        for (i, b) in blocks.iter().enumerate() {
            if !translatable(b) {
                continue;
            }
            if chunks.is_empty() || size + b.len() > CHUNK_CHARS {
                chunks.push(vec![]);
                size = 0;
            }
            size += b.len();
            chunks.last_mut().expect("just pushed").push(i);
        }
        let system = format!(
            "Translate the HTML the user sends into {}. Every block is wrapped in \
             <lumen-b i=\"N\">…</lumen-b>: keep those wrappers and their numbers, keep every \
             other tag and attribute exactly as it is, and translate only the human-readable \
             text. Keep names and code unchanged. Answer with the wrapped blocks only.",
            language_name(language)
        );
        let title = e.title.clone().unwrap_or_default();
        let mut title_out = None;
        for (n, chunk) in chunks.iter().enumerate() {
            let mut input = String::new();
            if n == 0 && !title.trim().is_empty() {
                input.push_str(&format!(
                    "<lumen-b i=\"999999\">{}</lumen-b>\n",
                    escape_text(&title)
                ));
            }
            for i in chunk {
                input.push_str(&format!("<lumen-b i=\"{i}\">{}</lumen-b>\n", blocks[*i]));
            }
            let reply = llm.complete(&system, &input, 32_000).await?;
            self.record_usage(llm, "translation", reply.usage).await;
            let mut got = parse_marked(&reply.text);
            if let Some(t) = got.remove(&999_999) {
                title_out = Some(html_to_text(&t).trim().to_string()).filter(|t| !t.is_empty());
            }
            translated.extend(got);
        }
        if chunks.is_empty() && !title.trim().is_empty() {
            let reply = llm
                .complete(
                    &format!(
                        "Translate this title into {}. Answer with the translation only.",
                        language_name(language)
                    ),
                    &title,
                    2048,
                )
                .await?;
            self.record_usage(llm, "translation", reply.usage).await;
            title_out = Some(reply.text.trim().to_string()).filter(|t| !t.is_empty());
        }
        let mut only = String::new();
        let mut both = String::new();
        let lang_attr = escape_text(language).replace('"', "");
        for (i, b) in blocks.iter().enumerate() {
            both.push_str(b);
            match translated.get(&i) {
                Some(t) => {
                    let clean = sanitize_html(t, base.as_ref());
                    only.push_str(&clean);
                    both.push_str(&format!(
                        "<div class=\"ai-tr\" lang=\"{lang_attr}\">{clean}</div>"
                    ));
                }
                None => only.push_str(b),
            }
        }
        Ok(EntryTranslation {
            entry_id: e.id,
            language: language.to_string(),
            title: title_out,
            description: None,
            content: Some(only),
            bilingual: Some(both),
            same_language: false,
        })
    }

    /// Order entries by how much they match the user's interests.
    pub async fn rank_entries(&self, uid: i64, ids: &[i64]) -> EngineResult<Vec<i64>> {
        let ids: Vec<i64> = self
            .db()
            .owned_ids(
                "entries",
                &ids.iter().copied().take(150).collect::<Vec<_>>(),
                uid,
            )
            .await?;
        if ids.len() < 2 {
            return Ok(ids);
        }
        let s = self.ai_settings(uid).await?;
        let mut lines = String::new();
        for id in &ids {
            let Ok(e) = self.db().entry(*id).await else {
                continue;
            };
            let feed = match e.feed_id {
                Some(f) => self
                    .db()
                    .feed(f)
                    .await
                    .ok()
                    .map(|f| f.display_title().to_string())
                    .unwrap_or_default(),
                None => String::new(),
            };
            lines.push_str(&format!(
                "{} | {} | {} | {}\n",
                e.id,
                feed,
                e.title.as_deref().unwrap_or("(untitled)"),
                truncate(e.description.as_deref().unwrap_or(""), 160)
            ));
        }
        let guidance = if s.timeline_ranking_prompt.trim().is_empty() {
            "Favour entries that are substantial, novel and likely to matter to the user; \
             push routine announcements, duplicates and filler down."
                .to_string()
        } else {
            s.timeline_ranking_prompt.trim().to_string()
        };
        let system = format!(
            "{}\n\nRank the entries the user sends (one per line: id | feed | title | \
             description) from most to least worth reading. {guidance} Answer with only a \
             JSON array of the ids.",
            self.base_system_prompt(uid).await
        );
        let llm = self.llm_for(uid, AiTask::Chat).await?;
        let reply = llm.complete(&system, &lines, 8192).await?;
        self.record_usage(&llm, "ranking", reply.usage).await;
        let ranked: Vec<i64> = serde_json::from_str(unfence(&reply.text))
            .map_err(|_| invalid("the model's ranking wasn't a list of ids; try again"))?;
        let mut out: Vec<i64> = vec![];
        for id in ranked.into_iter().chain(ids.iter().copied()) {
            if ids.contains(&id) && !out.contains(&id) {
                out.push(id);
            }
        }
        Ok(out)
    }

    /// Queue background summaries / translations (from rules).
    pub(crate) async fn enqueue_ai(
        &self,
        uid: Option<i64>,
        kind: &'static str,
        jobs: &[(i64, String)],
    ) -> EngineResult<()> {
        let Some(uid) = uid else { return Ok(()) };
        if jobs.is_empty() || !self.ai_ready(uid, AiTask::Chat).await {
            return Ok(());
        }
        let now = now_ms();
        for (id, language) in jobs {
            self.db()
                .enqueue_job(
                    kind,
                    Some(&format!("{id}:{language}")),
                    &AiJob {
                        entry_id: *id,
                        language: language.clone(),
                    },
                    now,
                )
                .await?;
        }
        self.0.jobs_wake.notify_one();
        Ok(())
    }

    pub(crate) async fn run_ai_job(&self, kind: &str, job: AiJob) -> EngineResult<()> {
        // Background work acts for the entry's owner.
        let Some(uid) = self.db().owner_of("entries", job.entry_id).await? else {
            return Ok(());
        };
        match kind {
            SUMMARY_JOB => {
                let req = SummaryRequest {
                    language: job.language,
                    ..Default::default()
                };
                self.summarize_entry(uid, job.entry_id, &req, false).await?;
            }
            _ => {
                let req = TranslateRequest {
                    entry_ids: vec![job.entry_id],
                    fields: TranslateFields::Content,
                    language: job.language,
                    auto: false,
                };
                self.translate_entries(uid, &req, false).await?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_and_markers() {
        let b = html_blocks("Intro <b>text</b><p>One</p><pre>code</pre><img src=x><p>Two</p>");
        assert_eq!(b[0], "<p>Intro <b>text</b></p>");
        assert_eq!(b.len(), 5);
        assert!(translatable(&b[1]));
        assert!(!translatable(&b[2]), "code stays");
        assert!(!translatable(&b[3]), "no words");
        let got = parse_marked(
            "```html\n<lumen-b i=\"1\"><p>Uno</p></lumen-b>\n<lumen-b i=\"4\"><p>Dos</p></lumen-b>\n```",
        );
        assert_eq!(got[&1], "<p>Uno</p>");
        assert_eq!(got[&4], "<p>Dos</p>");
        assert_eq!(unfence("```json\n[1,2]\n```"), "[1,2]");
        assert_eq!(unfence("[1]"), "[1]");
    }

    #[test]
    fn detects_missing_languages() {
        let mut es = vec![
            NewEntry {
                title: Some("Die Bundesregierung hat heute neue Pläne vorgestellt".into()),
                description: Some("Mehr Geld für Schulen und Straßen im ganzen Land.".into()),
                ..Default::default()
            },
            NewEntry {
                title: Some("x".into()),
                language: Some("fr".into()),
                ..Default::default()
            },
        ];
        fill_languages(&mut es);
        assert_eq!(es[0].language.as_deref(), Some("de"));
        assert_eq!(es[1].language.as_deref(), Some("fr"), "feed labels win");
    }
}
