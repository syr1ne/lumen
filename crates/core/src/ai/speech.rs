//! Text to speech for entries: an OpenAI-compatible `/audio/speech` endpoint
//! on one of the providers, or a local Piper binary with downloaded voices.
//! (The browser's own voices need nothing from the server.) Audio is cached
//! under `DATA_DIR/cache/tts`; Piper voices live in `DATA_DIR/piper`.

use std::{path::PathBuf, time::Duration};

use lumen_types::{PiperVoice, TtsEngine};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use crate::{Engine, EngineError, EngineResult, sanitize::truncate};

/// Characters read aloud at most (very long articles are cut).
const SPEECH_MAX: usize = 60_000;
/// Characters per `/audio/speech` request (the OpenAI limit is 4096).
const CHUNK: usize = 3800;
const VOICES_URL: &str = "https://huggingface.co/rhasspy/piper-voices/resolve/main/voices.json";
const VOICE_BASE: &str = "https://huggingface.co/rhasspy/piper-voices/resolve/main/";
const PIPER_TIMEOUT: Duration = Duration::from_secs(600);

fn invalid(m: impl Into<String>) -> EngineError {
    EngineError::Invalid(m.into())
}

/// Audio for an entry.
pub struct Speech {
    pub bytes: Vec<u8>,
    pub mime: &'static str,
}

/// Split text into pieces of at most `max` characters, at sentence ends
/// where possible.
pub fn chunks(text: &str, max: usize) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    for sentence in text.split_inclusive(['.', '!', '?', '\n', '。', '！', '？']) {
        if cur.chars().count() + sentence.chars().count() > max && !cur.trim().is_empty() {
            out.push(cur.trim().to_string());
            cur.clear();
        }
        if sentence.chars().count() > max {
            // One very long "sentence": cut it hard.
            let chars: Vec<char> = sentence.chars().collect();
            for piece in chars.chunks(max) {
                out.push(piece.iter().collect::<String>().trim().to_string());
            }
            continue;
        }
        cur.push_str(sentence);
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out.retain(|c| !c.is_empty());
    out
}

/// A voice key must be a plain file name like `en_US-lessac-medium`.
fn valid_voice(key: &str) -> bool {
    !key.is_empty()
        && key.len() < 100
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
        && !key.contains("..")
}

impl Engine {
    fn tts_cache_dir(&self) -> Option<PathBuf> {
        self.0.cache_dir.as_ref().map(|d| d.join("tts"))
    }

    fn piper_dir(&self) -> EngineResult<PathBuf> {
        self.0
            .cache_dir
            .as_ref()
            .and_then(|d| d.parent())
            .map(|d| d.join("piper"))
            .ok_or_else(|| invalid("Piper needs a data folder"))
    }

    /// Spoken audio of an entry (title and text), generated once and cached.
    pub async fn entry_speech(&self, uid: i64, id: i64) -> EngineResult<Speech> {
        self.db().owns("entries", id, uid).await?;
        let s = self.ai_settings(uid).await?.tts;
        let e = self.db().entry(id).await?;
        let text = format!(
            "{}.\n\n{}",
            e.title.as_deref().unwrap_or(""),
            super::reading::entry_text(&e)
        );
        let text = truncate(text.trim(), SPEECH_MAX);
        let (mime, ext) = match s.engine {
            TtsEngine::Provider => ("audio/mpeg", "mp3"),
            TtsEngine::Piper => ("audio/wav", "wav"),
            TtsEngine::Browser => {
                return Err(invalid(
                    "speech uses the browser's voices; nothing to fetch",
                ));
            }
        };
        let key = hex::encode(
            &Sha256::digest(
                format!(
                    "{:?}|{}|{:?}|{}|{text}",
                    s.engine, s.voice, s.provider, s.piper_path
                )
                .as_bytes(),
            )[..12],
        );
        let cached = self
            .tts_cache_dir()
            .map(|d| d.join(format!("{id}-{key}.{ext}")));
        if let Some(p) = &cached
            && let Ok(bytes) = tokio::fs::read(p).await
        {
            return Ok(Speech { bytes, mime });
        }
        let bytes = match s.engine {
            TtsEngine::Provider => {
                let m = &s.provider;
                if !m.is_set() {
                    return Err(invalid(
                        "choose a speech provider and model in Settings → AI",
                    ));
                }
                let llm = self
                    .llm(uid, m.provider_id.unwrap_or_default(), &m.model)
                    .await?;
                let mut out = vec![];
                for piece in chunks(&text, CHUNK) {
                    out.extend(llm.speech(&s.voice, &piece).await?);
                }
                out
            }
            _ => self.piper_speak(&s.voice, &text).await?,
        };
        if let Some(p) = cached {
            if let Some(dir) = p.parent() {
                let _ = tokio::fs::create_dir_all(dir).await;
            }
            let _ = tokio::fs::write(&p, &bytes).await;
        }
        Ok(Speech { bytes, mime })
    }

    async fn piper_speak(&self, voice: &str, text: &str) -> EngineResult<Vec<u8>> {
        if !valid_voice(voice) {
            return Err(invalid("choose a Piper voice in Settings → AI"));
        }
        let model = self.piper_dir()?.join(format!("{voice}.onnx"));
        if !model.exists() {
            return Err(invalid(format!("the voice {voice} isn't downloaded")));
        }
        let out = tempfile_path(&self.piper_dir()?, "wav");
        // Server configuration only: a per-user setting must never choose
        // which program the server runs.
        let configured = std::env::var("PIPER_PATH").unwrap_or_default();
        let bin = match configured.trim() {
            "" => "piper",
            p => p,
        };
        let mut child = tokio::process::Command::new(bin)
            .arg("--model")
            .arg(&model)
            .arg("--output_file")
            .arg(&out)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| invalid(format!("couldn't start Piper ({bin}): {e}")))?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(text.as_bytes())
                .await
                .map_err(|e| invalid(format!("Piper: {e}")))?;
        }
        let done = tokio::time::timeout(PIPER_TIMEOUT, child.wait_with_output())
            .await
            .map_err(|_| invalid("Piper took too long"))?
            .map_err(|e| invalid(format!("Piper: {e}")))?;
        if !done.status.success() {
            let err = String::from_utf8_lossy(&done.stderr);
            let _ = tokio::fs::remove_file(&out).await;
            return Err(invalid(format!(
                "Piper failed: {}",
                err.lines().last().unwrap_or("no details")
            )));
        }
        let bytes = tokio::fs::read(&out)
            .await
            .map_err(|e| invalid(format!("Piper wrote no audio: {e}")))?;
        let _ = tokio::fs::remove_file(&out).await;
        Ok(bytes)
    }

    /// Piper voices: the public catalogue, marked with what is downloaded.
    pub async fn piper_voices(&self) -> EngineResult<Vec<PiperVoice>> {
        let dir = self.piper_dir()?;
        let (_, client) = self.media_client().await?;
        let catalogue: serde_json::Value = client
            .get(VOICES_URL)
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .map_err(|e| invalid(format!("couldn't load the voice list: {e}")))?
            .json()
            .await
            .map_err(|e| invalid(format!("couldn't read the voice list: {e}")))?;
        let mut out: Vec<PiperVoice> = catalogue
            .as_object()
            .into_iter()
            .flatten()
            .map(|(key, v)| {
                let size = v["files"]
                    .as_object()
                    .into_iter()
                    .flatten()
                    .filter(|(p, _)| p.ends_with(".onnx"))
                    .filter_map(|(_, f)| f["size_bytes"].as_u64())
                    .sum();
                PiperVoice {
                    key: key.clone(),
                    language: v["language"]["code"].as_str().unwrap_or("").to_string(),
                    quality: v["quality"].as_str().unwrap_or("").to_string(),
                    size_bytes: size,
                    installed: dir.join(format!("{key}.onnx")).exists(),
                }
            })
            .collect();
        out.sort_by(|a, b| a.language.cmp(&b.language).then(a.key.cmp(&b.key)));
        Ok(out)
    }

    /// Download a Piper voice (model and its config).
    pub async fn install_piper_voice(&self, key: &str) -> EngineResult<()> {
        if !valid_voice(key) {
            return Err(invalid("not a voice name"));
        }
        let dir = self.piper_dir()?;
        let (_, client) = self.media_client().await?;
        let catalogue: serde_json::Value = client
            .get(VOICES_URL)
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .map_err(|e| invalid(e.to_string()))?
            .json()
            .await
            .map_err(|e| invalid(e.to_string()))?;
        let files = catalogue[key]["files"]
            .as_object()
            .ok_or_else(|| invalid("no such voice"))?;
        tokio::fs::create_dir_all(&dir)
            .await
            .map_err(|e| invalid(e.to_string()))?;
        for (path, _) in files
            .iter()
            .filter(|(p, _)| p.ends_with(".onnx") || p.ends_with(".onnx.json"))
        {
            let name = if path.ends_with(".onnx.json") {
                format!("{key}.onnx.json")
            } else {
                format!("{key}.onnx")
            };
            let resp = client
                .get(format!("{VOICE_BASE}{path}"))
                .timeout(Duration::from_secs(900))
                .send()
                .await
                .map_err(|e| invalid(format!("download failed: {e}")))?;
            if !resp.status().is_success() {
                return Err(invalid(format!("download failed: {}", resp.status())));
            }
            let bytes = resp
                .bytes()
                .await
                .map_err(|e| invalid(format!("download failed: {e}")))?;
            let tmp = dir.join(format!("{name}.part"));
            tokio::fs::write(&tmp, &bytes)
                .await
                .map_err(|e| invalid(e.to_string()))?;
            tokio::fs::rename(&tmp, dir.join(&name))
                .await
                .map_err(|e| invalid(e.to_string()))?;
        }
        Ok(())
    }

    pub async fn remove_piper_voice(&self, key: &str) -> EngineResult<()> {
        if !valid_voice(key) {
            return Err(invalid("not a voice name"));
        }
        let dir = self.piper_dir()?;
        for name in [format!("{key}.onnx"), format!("{key}.onnx.json")] {
            let _ = tokio::fs::remove_file(dir.join(name)).await;
        }
        Ok(())
    }
}

fn tempfile_path(dir: &std::path::Path, ext: &str) -> PathBuf {
    dir.join(format!(".speech-{}.{ext}", crate::secrets::random_token(8)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_split_at_sentences() {
        let c = chunks("One. Two! Three? Four.", 10);
        assert_eq!(c, ["One. Two!", "Three?", "Four."]);
        assert!(
            chunks(&"x".repeat(25), 10)
                .iter()
                .all(|p| p.chars().count() <= 10)
        );
        assert!(valid_voice("en_US-lessac-medium"));
        assert!(!valid_voice("../etc/passwd"));
        assert!(!valid_voice("a/b"));
    }
}
