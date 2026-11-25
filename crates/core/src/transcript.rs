//! Episode transcripts (`<podcast:transcript>`): fetched on demand, parsed into
//! timed cues (WebVTT, SRT, Podcasting 2.0 JSON) or plain paragraphs (HTML,
//! text), and cached per entry.

use futures::StreamExt;
use lumen_types::{Transcript, TranscriptCue};
use reqwest::header;
use scraper::{Html, Selector};

use crate::{Engine, EngineError, EngineResult, sanitize::collapse_ws};

/// Transcripts larger than this are refused.
const MAX_TRANSCRIPT_BYTES: usize = 8 * 1024 * 1024;
/// Short consecutive cues from the same speaker are merged up to this length,
/// so the transcript reads as sentences rather than three-word captions.
const MERGE_CHARS: usize = 260;

impl Engine {
    /// The parsed transcript of an entry (cached after the first fetch).
    pub async fn transcript(&self, entry_id: i64) -> EngineResult<Transcript> {
        let entry = self.db().entry(entry_id).await?;
        let Some(att) = entry.transcript().cloned() else {
            return match self.db().generated_transcript(entry_id).await? {
                Some(t) => Ok(t),
                None => Err(EngineError::Invalid(
                    "this episode has no transcript".into(),
                )),
            };
        };
        if let Some(t) = self.db().cached_transcript(entry_id, &att.url).await? {
            return Ok(t);
        }
        let (_, client) = self.media_client().await?;
        let resp = client
            .get(&att.url)
            .header(
                header::ACCEPT,
                "text/vtt, application/json, application/srt, text/html;q=0.8, text/plain;q=0.5",
            )
            .send()
            .await
            .map_err(|e| EngineError::Invalid(format!("couldn't fetch the transcript: {e}")))?;
        if !resp.status().is_success() {
            return Err(EngineError::Invalid(format!(
                "the transcript server answered {}",
                resp.status()
            )));
        }
        let ct = resp
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(|s| {
                s.split(';')
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase()
            });
        let mut body = Vec::new();
        let mut stream = resp.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| EngineError::Invalid(e.to_string()))?;
            body.extend_from_slice(&chunk);
            if body.len() > MAX_TRANSCRIPT_BYTES {
                return Err(EngineError::Invalid("the transcript is too large".into()));
            }
        }
        let text = String::from_utf8_lossy(&body).into_owned();
        let hint = att.mime.or(ct);
        let url = att.url.clone();
        let t = tokio::task::spawn_blocking(move || parse(&text, hint.as_deref(), url))
            .await
            .map_err(|e| EngineError::Other(e.into()))?;
        if t.cues.is_empty() && t.paragraphs.is_empty() {
            return Err(EngineError::Invalid("the transcript is empty".into()));
        }
        self.db().save_transcript(entry_id, &t).await?;
        Ok(t)
    }
}

/// Audio sent for transcription at most (the common provider limit).
const MAX_AUDIO_BYTES: usize = 25 * 1024 * 1024;

impl Engine {
    /// Transcribe an episode with the transcription model; the result is
    /// stored as the entry's transcript.
    pub async fn transcribe_entry(&self, uid: i64, entry_id: i64) -> EngineResult<Transcript> {
        self.db().owns("entries", entry_id, uid).await?;
        let entry = self.db().entry(entry_id).await?;
        if entry.transcript().is_some() {
            return Err(EngineError::Invalid(
                "this episode already has a transcript".into(),
            ));
        }
        let att = entry
            .audio()
            .cloned()
            .ok_or_else(|| EngineError::Invalid("this entry has no audio".into()))?;
        let llm = self
            .llm_for(uid, lumen_types::AiTask::Transcription)
            .await?;
        if !llm.kind.has_transcription() {
            return Err(EngineError::Invalid(
                "this provider can't transcribe audio; choose an OpenAI or OpenAI-compatible one"
                    .into(),
            ));
        }
        let (_, client) = self.media_client().await?;
        let resp = client
            .get(&att.url)
            .send()
            .await
            .map_err(|e| EngineError::Invalid(format!("couldn't download the audio: {e}")))?;
        if !resp.status().is_success() {
            return Err(EngineError::Invalid(format!(
                "the audio server answered {}",
                resp.status()
            )));
        }
        if resp
            .content_length()
            .is_some_and(|n| n as usize > MAX_AUDIO_BYTES)
        {
            return Err(EngineError::Invalid(
                "the episode is over 25 MB, too large to transcribe".into(),
            ));
        }
        let mut audio = Vec::new();
        let mut stream = resp.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| EngineError::Invalid(e.to_string()))?;
            audio.extend_from_slice(&chunk);
            if audio.len() > MAX_AUDIO_BYTES {
                return Err(EngineError::Invalid(
                    "the episode is over 25 MB, too large to transcribe".into(),
                ));
            }
        }
        let name = url::Url::parse(&att.url)
            .ok()
            .and_then(|u| {
                u.path_segments()
                    .and_then(|mut s| s.next_back().map(String::from))
            })
            .filter(|n| n.contains('.'))
            .unwrap_or_else(|| "episode.mp3".into());
        let mime = att.mime.clone().unwrap_or_else(|| "audio/mpeg".into());
        let vtt = llm.transcribe(audio, &name, &mime).await?;
        let url = format!("ai:{}", llm.model);
        let t = tokio::task::spawn_blocking(move || {
            let hint = if vtt.trim_start().starts_with("WEBVTT") {
                Some("text/vtt")
            } else {
                Some("text/plain")
            };
            parse(&vtt, hint, url)
        })
        .await
        .map_err(|e| EngineError::Other(e.into()))?;
        if t.cues.is_empty() && t.paragraphs.is_empty() {
            return Err(EngineError::Invalid(
                "the transcription came back empty".into(),
            ));
        }
        self.db().save_transcript(entry_id, &t).await?;
        Ok(t)
    }
}

#[derive(Debug, PartialEq, Clone, Copy)]
enum Format {
    Vtt,
    Srt,
    Json,
    Html,
    Text,
}

fn detect(body: &str, mime: Option<&str>, url: &str) -> Format {
    let head = body.trim_start_matches('\u{feff}').trim_start();
    if head.starts_with("WEBVTT") {
        return Format::Vtt;
    }
    match mime.unwrap_or("") {
        "text/vtt" => return Format::Vtt,
        "application/srt" | "application/x-subrip" | "text/srt" => return Format::Srt,
        "application/json" => return Format::Json,
        "text/html" => return Format::Html,
        _ => {}
    }
    let path = url
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if path.ends_with(".vtt") {
        Format::Vtt
    } else if path.ends_with(".srt") {
        Format::Srt
    } else if head.starts_with('{') || path.ends_with(".json") {
        Format::Json
    } else if head.starts_with('<') || path.ends_with(".html") || path.ends_with(".htm") {
        Format::Html
    } else if head.lines().take(6).any(|l| l.contains("-->")) {
        Format::Srt
    } else {
        Format::Text
    }
}

/// Parse a transcript body. `mime` and the URL help pick the format; the
/// content itself wins when it is unambiguous.
pub fn parse(body: &str, mime: Option<&str>, url: String) -> Transcript {
    let body = body.trim_start_matches('\u{feff}');
    let (cues, paragraphs) = match detect(body, mime, &url) {
        Format::Vtt | Format::Srt => (merge(parse_cues(body)), vec![]),
        Format::Json => (merge(parse_json(body)), vec![]),
        Format::Html => (vec![], html_paragraphs(body)),
        Format::Text => (
            vec![],
            body.split("\n\n")
                .map(collapse_ws)
                .filter(|p| !p.is_empty())
                .collect(),
        ),
    };
    Transcript {
        url,
        cues,
        paragraphs,
    }
}

/// `01:02:03.500`, `02:03.5`, `00:00:01,000` → seconds.
fn parse_time(s: &str) -> Option<f64> {
    let s = s.trim().replace(',', ".");
    let mut total = 0.0;
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() < 2 || parts.len() > 3 {
        return None;
    }
    for p in parts {
        total = total * 60.0 + p.parse::<f64>().ok()?;
    }
    total.is_finite().then_some(total)
}

/// WebVTT and SRT share the cue structure: optional id, a `start --> end`
/// line, then text lines until a blank line.
fn parse_cues(body: &str) -> Vec<TranscriptCue> {
    let mut out = vec![];
    let normalized = body.replace("\r\n", "\n").replace('\r', "\n");
    for block in normalized.split("\n\n") {
        let mut lines = block.lines().skip_while(|l| !l.contains("-->"));
        let Some(timing) = lines.next() else { continue };
        let mut parts = timing.split("-->");
        let (Some(a), Some(b)) = (parts.next(), parts.next()) else {
            continue;
        };
        let Some(start) = parse_time(a) else { continue };
        // The end time may be followed by cue settings (`align:start …`).
        let end = parse_time(b.split_whitespace().next().unwrap_or(""));
        let raw = lines.collect::<Vec<_>>().join(" ");
        let (speaker, text) = strip_cue_markup(&raw);
        if !text.is_empty() {
            out.push(TranscriptCue {
                start,
                end,
                text,
                speaker,
            });
        }
    }
    out
}

/// Remove cue tags (`<v Name>`, `<b>`, `<00:01.000>`…), keeping the voice
/// name as the speaker. Also handles the `Name: text` convention of SRTs.
fn strip_cue_markup(raw: &str) -> (Option<String>, String) {
    let mut speaker = None;
    let mut text = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(i) = rest.find('<') {
        text.push_str(&rest[..i]);
        let Some(j) = rest[i..].find('>') else {
            text.push_str(&rest[i..]);
            rest = "";
            break;
        };
        let tag = &rest[i + 1..i + j];
        // `<v Name>` or `<v.class Name>`.
        if (tag.starts_with("v ") || tag.starts_with("v."))
            && let Some((_, name)) = tag.split_once(' ')
            && !name.trim().is_empty()
        {
            speaker = Some(name.trim().to_string());
        }
        rest = &rest[i + j + 1..];
    }
    text.push_str(rest);
    let text = collapse_ws(
        &text
            .replace("&amp;", "&")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&nbsp;", " "),
    );
    (speaker, text)
}

fn parse_json(body: &str) -> Vec<TranscriptCue> {
    #[derive(serde::Deserialize)]
    struct Doc {
        #[serde(default)]
        segments: Vec<Seg>,
    }
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Seg {
        start_time: f64,
        end_time: Option<f64>,
        #[serde(default)]
        body: String,
        speaker: Option<String>,
    }
    let Ok(doc) = serde_json::from_str::<Doc>(body) else {
        return vec![];
    };
    doc.segments
        .into_iter()
        .filter(|s| s.start_time.is_finite())
        .map(|s| TranscriptCue {
            start: s.start_time,
            end: s.end_time,
            text: collapse_ws(&s.body),
            speaker: s.speaker.filter(|s| !s.trim().is_empty()),
        })
        .filter(|c| !c.text.is_empty())
        .collect()
}

/// Join short consecutive cues by the same speaker into readable chunks,
/// ending a chunk at sentence ends once it is long enough.
fn merge(cues: Vec<TranscriptCue>) -> Vec<TranscriptCue> {
    let mut out: Vec<TranscriptCue> = Vec::with_capacity(cues.len() / 2);
    for c in cues {
        if let Some(last) = out.last_mut() {
            let same_speaker = c.speaker.is_none() || c.speaker == last.speaker;
            let sentence_done = last.text.ends_with(['.', '?', '!', '…', '"']);
            let long = last.text.len() >= MERGE_CHARS / 2;
            if same_speaker
                && last.text.len() + c.text.len() < MERGE_CHARS
                && !(sentence_done && long)
            {
                last.text.push(' ');
                last.text.push_str(&c.text);
                last.end = c.end.or(last.end);
                continue;
            }
        }
        out.push(c);
    }
    out
}

fn html_paragraphs(body: &str) -> Vec<String> {
    let doc = Html::parse_document(body);
    let sel = Selector::parse("p, li, h1, h2, h3, h4, blockquote").expect("static selector");
    let paras: Vec<String> = doc
        .select(&sel)
        .map(|e| collapse_ws(&e.text().collect::<Vec<_>>().join(" ")))
        .filter(|p| !p.is_empty())
        .collect();
    if paras.is_empty() {
        let text = collapse_ws(&doc.root_element().text().collect::<Vec<_>>().join(" "));
        if text.is_empty() { vec![] } else { vec![text] }
    } else {
        paras
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_webvtt_with_voices_and_settings() {
        let vtt = "WEBVTT\n\nNOTE a comment\n\n1\n00:00:01.000 --> 00:00:03.500 align:start\n<v Ana>Hello <b>there</b>.</v>\n\n00:04.000 --> 00:06.000\n<v Ben>Hi Ana, welcome back to the show.\n";
        let t = parse(vtt, None, "https://x/t.vtt".into());
        assert_eq!(t.cues.len(), 2);
        assert_eq!(t.cues[0].start, 1.0);
        assert_eq!(t.cues[0].end, Some(3.5));
        assert_eq!(t.cues[0].speaker.as_deref(), Some("Ana"));
        assert_eq!(t.cues[0].text, "Hello there.");
        assert_eq!(t.cues[1].start, 4.0);
        assert_eq!(t.cues[1].speaker.as_deref(), Some("Ben"));
    }

    #[test]
    fn parses_srt_and_merges_short_cues() {
        let srt = "1\r\n00:00:00,500 --> 00:00:01,000\r\nSo today\r\n\r\n2\r\n00:00:01,000 --> 00:00:02,000\r\nwe talk about\r\n\r\n3\r\n00:00:02,000 --> 00:00:03,000\r\nfeeds.\r\n";
        let t = parse(srt, Some("application/srt"), "https://x/t".into());
        assert_eq!(t.cues.len(), 1);
        assert_eq!(t.cues[0].text, "So today we talk about feeds.");
        assert_eq!(t.cues[0].start, 0.5);
        assert_eq!(t.cues[0].end, Some(3.0));
    }

    #[test]
    fn parses_podcast_json() {
        let json = r#"{"version":"1.0.0","segments":[
            {"speaker":"Ana","startTime":0.2,"endTime":1.5,"body":"Welcome."},
            {"speaker":"Ben","startTime":1.6,"endTime":2.5,"body":"Thanks!"}]}"#;
        let t = parse(json, Some("application/json"), "https://x/t.json".into());
        assert_eq!(t.cues.len(), 2);
        assert_eq!(t.cues[1].speaker.as_deref(), Some("Ben"));
        assert_eq!(t.cues[1].start, 1.6);
    }

    #[test]
    fn html_and_text_become_paragraphs() {
        let t = parse(
            "<html><body><p>First   part.</p><p>Second.</p></body></html>",
            Some("text/html"),
            "https://x/t.html".into(),
        );
        assert!(t.cues.is_empty());
        assert_eq!(t.paragraphs, vec!["First part.", "Second."]);
        let t = parse("One.\n\nTwo.", Some("text/plain"), "https://x/t.txt".into());
        assert_eq!(t.paragraphs, vec!["One.", "Two."]);
    }

    #[test]
    fn time_formats() {
        assert_eq!(parse_time("01:02:03.5"), Some(3723.5));
        assert_eq!(parse_time("02:03"), Some(123.0));
        assert_eq!(parse_time("00:00:01,250"), Some(1.25));
        assert_eq!(parse_time("garbage"), None);
    }
}
