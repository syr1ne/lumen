//! The image proxy's disk cache: images fetched through `/proxy/image` are
//! kept on disk, so the next person (or the next visit) doesn't fetch them
//! again. Off while its size is 0 (the server's default is 1 GB).
//!
//! One file per image, named by the SHA-256 of its key (so no input reaches
//! a path), holding the content type on the first line and then the bytes.
//! The key is the image's address, or [`variant_key`] for a resized copy. Files are written under a temporary name and renamed. Entries
//! older than [`MAX_AGE`] are ignored and removed. When the cache grows past
//! its size, the oldest files go until it is at 80%.

use std::{
    io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, SystemTime},
};

use bytes::Bytes;
use sha2::{Digest, Sha256};

/// How long a cached image is served.
pub const MAX_AGE: Duration = Duration::from_secs(7 * 86_400);

/// The key a resized copy of `url` is kept under: the address and the
/// width on separate lines (addresses never hold a line break, so no
/// address is the key of another's copy).
pub fn variant_key(url: &str, width: u32) -> String {
    format!("{url}\n{width}w")
}

/// The disk cache. Cheap to share behind an `Arc`.
#[derive(Debug)]
pub struct ImageCache {
    dir: Option<PathBuf>,
    max_bytes: AtomicU64,
    /// Bytes on disk, approximately (exact after each scan).
    used: AtomicU64,
    /// Whether `used` has been measured since startup.
    scanned: AtomicBool,
    evicting: AtomicBool,
}

impl ImageCache {
    /// A cache in `dir` (created when first used); `None` never caches.
    pub fn new(dir: Option<PathBuf>) -> Arc<Self> {
        Arc::new(Self {
            dir,
            max_bytes: AtomicU64::new(0),
            used: AtomicU64::new(0),
            scanned: AtomicBool::new(false),
            evicting: AtomicBool::new(false),
        })
    }

    pub fn set_max_bytes(self: &Arc<Self>, max: u64) {
        let before = self.max_bytes.swap(max, Ordering::Relaxed);
        if max < before {
            self.evict_soon();
        }
    }

    /// Whether images are kept (a directory and a size above 0).
    pub fn is_enabled(&self) -> bool {
        self.enabled().is_some()
    }

    fn enabled(&self) -> Option<&Path> {
        self.dir
            .as_deref()
            .filter(|_| self.max_bytes.load(Ordering::Relaxed) > 0)
    }

    fn path(dir: &Path, url: &str) -> PathBuf {
        let hex: String = Sha256::digest(url.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        dir.join(&hex[..2]).join(hex)
    }

    /// A cached image: its content type and bytes.
    pub async fn get(&self, url: &str) -> Option<(String, Bytes)> {
        let dir = self.enabled()?;
        let path = Self::path(dir, url);
        let meta = tokio::fs::metadata(&path).await.ok()?;
        let fresh = meta
            .modified()
            .ok()
            .and_then(|m| SystemTime::now().duration_since(m).ok())
            .is_some_and(|age| age < MAX_AGE);
        if !fresh {
            let _ = tokio::fs::remove_file(&path).await;
            return None;
        }
        let data = tokio::fs::read(&path).await.ok()?;
        let split = data.iter().position(|&b| b == b'\n')?;
        let content_type = std::str::from_utf8(&data[..split]).ok()?.to_owned();
        Some((content_type, Bytes::from(data).slice(split + 1..)))
    }

    /// Stores an image. Images bigger than an eighth of the cache are not
    /// kept. Failures are logged and otherwise ignored.
    pub async fn put(self: &Arc<Self>, url: &str, content_type: &str, body: &Bytes) {
        let Some(dir) = self.enabled() else {
            return;
        };
        let max = self.max_bytes.load(Ordering::Relaxed);
        let size = body.len() as u64 + content_type.len() as u64 + 1;
        if size > max / 8 || content_type.contains('\n') {
            return;
        }
        let path = Self::path(dir, url);
        if let Err(e) = write_atomically(&path, content_type, body).await {
            tracing::debug!(error = %e, "couldn't cache an image");
            return;
        }
        let used = self.used.fetch_add(size, Ordering::Relaxed) + size;
        if used > max || !self.scanned.load(Ordering::Relaxed) {
            self.evict_soon();
        }
    }

    /// Measures the cache and trims it to size, in the background (once at
    /// a time).
    fn evict_soon(self: &Arc<Self>) {
        let Some(dir) = self.dir.clone() else {
            return;
        };
        if self.evicting.swap(true, Ordering::AcqRel) {
            return;
        }
        let me = self.clone();
        tokio::task::spawn_blocking(move || {
            let max = me.max_bytes.load(Ordering::Relaxed);
            match trim(&dir, max) {
                Ok(left) => {
                    me.used.store(left, Ordering::Relaxed);
                    me.scanned.store(true, Ordering::Relaxed);
                }
                Err(e) => tracing::warn!(error = %e, "trimming the image cache failed"),
            }
            me.evicting.store(false, Ordering::Release);
        });
    }

    /// Bytes on disk now (measured).
    pub async fn used_bytes(&self) -> u64 {
        let Some(dir) = self.dir.clone() else {
            return 0;
        };
        let total = tokio::task::spawn_blocking(move || {
            files(&dir).map(|f| f.iter().map(|(_, size, _)| size).sum::<u64>())
        })
        .await
        .ok()
        .and_then(Result::ok)
        .unwrap_or(0);
        self.used.store(total, Ordering::Relaxed);
        total
    }

    /// Deletes every cached image; returns the bytes freed.
    pub async fn clear(&self) -> u64 {
        let Some(dir) = self.dir.clone() else {
            return 0;
        };
        let freed = tokio::task::spawn_blocking(move || -> io::Result<u64> {
            let before: u64 = files(&dir)?.iter().map(|(_, size, _)| size).sum();
            Ok(before - trim(&dir, 0)?)
        })
        .await
        .ok()
        .and_then(Result::ok)
        .unwrap_or(0);
        self.used.store(0, Ordering::Relaxed);
        self.scanned.store(true, Ordering::Relaxed);
        freed
    }
}

async fn write_atomically(path: &Path, content_type: &str, body: &Bytes) -> io::Result<()> {
    let parent = path.parent().expect("cache files are in a subdirectory");
    tokio::fs::create_dir_all(parent).await?;
    let mut tmp = path.as_os_str().to_owned();
    let mut nonce = [0u8; 8];
    getrandom::fill(&mut nonce).expect("the OS random number generator works");
    tmp.push(format!(".tmp{}", u64::from_le_bytes(nonce)));
    let tmp = PathBuf::from(tmp);
    let mut data = Vec::with_capacity(content_type.len() + 1 + body.len());
    data.extend_from_slice(content_type.as_bytes());
    data.push(b'\n');
    data.extend_from_slice(body);
    tokio::fs::write(&tmp, data).await?;
    if let Err(e) = tokio::fs::rename(&tmp, path).await {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(e);
    }
    Ok(())
}

/// Every file in the cache: path, size and modification time.
fn files(dir: &Path) -> io::Result<Vec<(PathBuf, u64, SystemTime)>> {
    let mut out = Vec::new();
    let top = match std::fs::read_dir(dir) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(out),
        Err(e) => return Err(e),
    };
    for sub in top.flatten() {
        if !sub.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(sub.path()) else {
            continue;
        };
        for f in entries.flatten() {
            if let Ok(meta) = f.metadata()
                && meta.is_file()
            {
                let at = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                out.push((f.path(), meta.len(), at));
            }
        }
    }
    Ok(out)
}

/// Deletes expired files, then the oldest until the cache is at 80% of
/// `max` (everything when `max` is 0). Returns the bytes left.
fn trim(dir: &Path, max: u64) -> io::Result<u64> {
    let mut all = files(dir)?;
    all.sort_by_key(|(_, _, at)| *at);
    let mut total: u64 = all.iter().map(|(_, size, _)| size).sum();
    let target = max / 10 * 8;
    let now = SystemTime::now();
    for (path, size, at) in all {
        let expired = now.duration_since(at).is_ok_and(|age| age >= MAX_AGE);
        if (total > target || expired) && std::fs::remove_file(&path).is_ok() {
            total -= size;
        }
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "lumen-image-cache-test-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    async fn settle(cache: &ImageCache) {
        for _ in 0..200 {
            if !cache.evicting.load(Ordering::Acquire) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    #[tokio::test]
    async fn off_until_sized_then_round_trips() {
        let dir = temp_dir("round");
        let cache = ImageCache::new(Some(dir.clone()));
        let img = Bytes::from_static(b"\x89PNG\n\x00data");
        cache.put("https://x.test/a.png", "image/png", &img).await;
        assert!(cache.get("https://x.test/a.png").await.is_none(), "off");
        cache.set_max_bytes(1024 * 1024);
        cache.put("https://x.test/a.png", "image/png", &img).await;
        let (ct, body) = cache.get("https://x.test/a.png").await.unwrap();
        assert_eq!(ct, "image/png");
        assert_eq!(
            body, img,
            "bytes after the first newline are kept as they are"
        );
        assert!(cache.get("https://x.test/other.png").await.is_none());
        settle(&cache).await;
        assert!(cache.used_bytes().await > 0);
        assert!(cache.clear().await > 0);
        assert!(cache.get("https://x.test/a.png").await.is_none());
        assert_eq!(cache.used_bytes().await, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn resized_copies_have_their_own_keys() {
        let dir = temp_dir("variants");
        let cache = ImageCache::new(Some(dir.clone()));
        cache.set_max_bytes(1024 * 1024);
        assert!(cache.is_enabled());
        let url = "https://x.test/a.jpg";
        let small = variant_key(url, 320);
        assert_ne!(small, url);
        assert_ne!(small, variant_key(url, 480));
        assert_ne!(small, variant_key("https://x.test/a.jpg\n320w", 320));
        cache
            .put(url, "image/jpeg", &Bytes::from_static(b"original"))
            .await;
        cache
            .put(&small, "image/jpeg", &Bytes::from_static(b"small"))
            .await;
        assert_eq!(cache.get(url).await.unwrap().1, "original");
        assert_eq!(cache.get(&small).await.unwrap().1, "small");
        assert!(cache.get(&variant_key(url, 480)).await.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn stays_within_its_size() {
        let dir = temp_dir("trim");
        let cache = ImageCache::new(Some(dir.clone()));
        cache.set_max_bytes(8000);
        let img = Bytes::from(vec![7u8; 900]);
        // Too big for the cache (over an eighth): not kept.
        cache
            .put(
                "https://x.test/big",
                "image/png",
                &Bytes::from(vec![0u8; 1500]),
            )
            .await;
        assert!(cache.get("https://x.test/big").await.is_none());
        for i in 0..20 {
            cache
                .put(&format!("https://x.test/{i}"), "image/png", &img)
                .await;
            settle(&cache).await;
        }
        settle(&cache).await;
        let used = cache.used_bytes().await;
        assert!(used > 0 && used <= 8000, "{used}");
        // Shrinking the cache trims it.
        cache.set_max_bytes(2000);
        settle(&cache).await;
        assert!(cache.used_bytes().await <= 2000);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
