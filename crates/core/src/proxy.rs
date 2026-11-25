//! Image proxy with a size-bounded disk cache.
//!
//! The UI loads feed images through `/api/proxy/image?url=…` so image hosts see
//! Lumen instead of the reader (no IP, cookies or referrer leak), hotlink
//! protection doesn't break images, and repeat views come from disk.

use std::{
    path::{Path, PathBuf},
    sync::atomic::Ordering,
    time::SystemTime,
};

use bytes::Bytes;
use lumen_db::settings::MediaSettings;
use sha2::{Digest, Sha256};

use crate::{Engine, EngineError, EngineResult, media::MAX_IMAGE_BYTES};

/// Run a cache eviction pass after this many new cache files.
const EVICT_EVERY_WRITES: u64 = 64;

#[derive(Debug, Clone)]
pub struct ProxiedImage {
    pub bytes: Bytes,
    pub content_type: String,
    pub from_cache: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum ProxyError {
    #[error("only http(s) image URLs can be proxied")]
    BadUrl,
    #[error("upstream did not return an image")]
    NotAnImage,
    #[error("could not fetch the image")]
    Upstream,
}

impl Engine {
    fn image_cache_dir(&self) -> Option<PathBuf> {
        self.0.cache_dir.as_ref().map(|d| d.join("images"))
    }

    pub async fn proxied_image(&self, url: &str) -> EngineResult<ProxiedImage> {
        let parsed = url::Url::parse(url).map_err(|_| proxy_err(ProxyError::BadUrl))?;
        if !matches!(parsed.scheme(), "http" | "https") || crate::net::check_url(&parsed).is_err() {
            return Err(proxy_err(ProxyError::BadUrl));
        }
        let settings: MediaSettings = self.db().settings().await?;
        let key = hex::encode(Sha256::digest(parsed.as_str().as_bytes()));
        let paths = self
            .image_cache_dir()
            .filter(|_| settings.image_cache_mb > 0)
            .map(|dir| cache_paths(&dir, &key));

        if let Some((bin, ct)) = &paths
            && let (Ok(bytes), Ok(content_type)) = (
                tokio::fs::read(bin).await,
                tokio::fs::read_to_string(ct).await,
            )
        {
            // Touch for LRU eviction.
            let bin = bin.clone();
            let _ = tokio::task::spawn_blocking(move || {
                std::fs::File::options()
                    .write(true)
                    .open(&bin)
                    .and_then(|f| f.set_modified(SystemTime::now()))
            })
            .await;
            return Ok(ProxiedImage {
                bytes: bytes.into(),
                content_type,
                from_cache: true,
            });
        }

        let (fetch_settings, client) = self.media_client().await?;
        let _permit = self
            .host_semaphore(parsed.as_str(), fetch_settings.per_host_concurrency)
            .acquire_owned()
            .await;
        let (bytes, ct) = crate::media::fetch_image(&client, parsed.as_str(), MAX_IMAGE_BYTES)
            .await
            .ok_or_else(|| proxy_err(ProxyError::Upstream))?;
        let content_type = image_content_type(ct.as_deref(), &bytes)
            .ok_or_else(|| proxy_err(ProxyError::NotAnImage))?;

        if let Some((bin, ct_path)) = paths {
            if let Err(e) = write_cache(&bin, &ct_path, &bytes, &content_type).await {
                tracing::debug!(error = %e, "could not write image cache");
            } else if self.0.cache_writes.fetch_add(1, Ordering::Relaxed) % EVICT_EVERY_WRITES
                == EVICT_EVERY_WRITES - 1
            {
                let engine = self.clone();
                tokio::spawn(async move {
                    let _ = engine.evict_image_cache().await;
                });
            }
        }
        Ok(ProxiedImage {
            bytes,
            content_type,
            from_cache: false,
        })
    }

    /// Delete least-recently-used cached images until the cache fits the limit.
    pub async fn evict_image_cache(&self) -> EngineResult<u64> {
        let Some(dir) = self.image_cache_dir() else {
            return Ok(0);
        };
        let settings: MediaSettings = self.db().settings().await?;
        let limit = settings.image_cache_mb * 1024 * 1024;
        tokio::task::spawn_blocking(move || evict(&dir, limit))
            .await
            .map_err(|e| EngineError::Other(e.into()))?
            .map_err(|e| EngineError::Other(e.into()))
    }

    /// Total bytes in the image cache.
    /// Delete every cached image. Returns the bytes freed.
    pub async fn clear_image_cache(&self) -> EngineResult<u64> {
        let Some(dir) = self.image_cache_dir() else {
            return Ok(0);
        };
        let freed = self.image_cache_size().await;
        match tokio::fs::remove_dir_all(&dir).await {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(EngineError::Other(e.into())),
        }
        Ok(freed)
    }

    pub async fn image_cache_size(&self) -> u64 {
        let Some(dir) = self.image_cache_dir() else {
            return 0;
        };
        tokio::task::spawn_blocking(move || list_cache(&dir).iter().map(|(_, len, _)| len).sum())
            .await
            .unwrap_or(0)
    }
}

fn proxy_err(e: ProxyError) -> EngineError {
    EngineError::Proxy(e)
}

fn cache_paths(dir: &Path, key: &str) -> (PathBuf, PathBuf) {
    let sub = dir.join(&key[..2]);
    (
        sub.join(format!("{key}.bin")),
        sub.join(format!("{key}.ct")),
    )
}

async fn write_cache(
    bin: &Path,
    ct: &Path,
    bytes: &[u8],
    content_type: &str,
) -> std::io::Result<()> {
    if let Some(parent) = bin.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    // Write-then-rename so readers never see a partial file.
    let tmp = bin.with_extension("tmp");
    tokio::fs::write(&tmp, bytes).await?;
    tokio::fs::write(ct, content_type).await?;
    tokio::fs::rename(&tmp, bin).await
}

/// `(path, size, mtime)` of every cached image body.
fn list_cache(dir: &Path) -> Vec<(PathBuf, u64, SystemTime)> {
    let mut out = vec![];
    let Ok(subdirs) = std::fs::read_dir(dir) else {
        return out;
    };
    for sub in subdirs.flatten() {
        let Ok(files) = std::fs::read_dir(sub.path()) else {
            continue;
        };
        for f in files.flatten() {
            let p = f.path();
            if p.extension().is_some_and(|e| e == "bin")
                && let Ok(meta) = f.metadata()
            {
                out.push((
                    p,
                    meta.len(),
                    meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                ));
            }
        }
    }
    out
}

fn evict(dir: &Path, limit: u64) -> std::io::Result<u64> {
    let mut files = list_cache(dir);
    let mut total: u64 = files.iter().map(|(_, l, _)| l).sum();
    if total <= limit {
        return Ok(0);
    }
    files.sort_by_key(|(_, _, m)| *m);
    let mut removed = 0;
    for (p, len, _) in files {
        if total <= limit {
            break;
        }
        let _ = std::fs::remove_file(p.with_extension("ct"));
        if std::fs::remove_file(&p).is_ok() {
            total -= len;
            removed += 1;
        }
    }
    Ok(removed)
}

/// Accept only real images: trust an `image/*` header, otherwise sniff.
fn image_content_type(header: Option<&str>, bytes: &[u8]) -> Option<String> {
    let header = header.map(|h| {
        h.split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase()
    });
    if let Some(h) = header.as_deref().filter(|h| h.starts_with("image/")) {
        return Some(h.to_string());
    }
    let sniffed = image::guess_format(bytes).ok()?;
    Some(sniffed.to_mime_type().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_type_detection() {
        assert_eq!(
            image_content_type(Some("image/webp; q=1"), b"x").as_deref(),
            Some("image/webp")
        );
        let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
        assert_eq!(
            image_content_type(Some("application/octet-stream"), png).as_deref(),
            Some("image/png")
        );
        assert_eq!(image_content_type(Some("text/html"), b"<html>"), None);
    }

    #[test]
    fn lru_eviction() {
        let dir = tempfile::tempdir().unwrap();
        for (i, key) in ["aa11", "bb22", "cc33"].iter().enumerate() {
            let (bin, ct) = cache_paths(dir.path(), key);
            std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
            std::fs::write(&bin, vec![0u8; 1000]).unwrap();
            std::fs::write(&ct, "image/png").unwrap();
            let t = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000 + i as u64);
            std::fs::File::options()
                .write(true)
                .open(&bin)
                .unwrap()
                .set_modified(t)
                .unwrap();
        }
        assert_eq!(evict(dir.path(), 5000).unwrap(), 0);
        assert_eq!(evict(dir.path(), 2000).unwrap(), 1);
        let left: Vec<String> = list_cache(dir.path())
            .iter()
            .map(|(p, _, _)| p.file_stem().unwrap().to_string_lossy().into())
            .collect();
        assert!(
            !left.contains(&"aa11".to_string()),
            "oldest evicted first: {left:?}"
        );
        assert!(
            !cache_paths(dir.path(), "aa11").1.exists(),
            "sidecar removed too"
        );
    }
}
