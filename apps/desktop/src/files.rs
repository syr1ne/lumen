//! Saving exports (OPML, the account's data, rules, quote cards) to the
//! Downloads folder. The web view can't download files itself in the
//! desktop app, so it hands the shell the bytes and a suggested name; the
//! shell picks the folder, cleans the name and never overwrites anything.

use std::path::{Path, PathBuf};

/// Largest export the page may hand over.
pub const MAX_EXPORT: usize = 64 * 1024 * 1024;

/// File types an export may have. Nothing the system would run when the
/// file is opened (`.command`, `.sh`, `.exe`, `.app`…).
const EXTENSIONS: &[&str] = &["json", "opml", "xml", "png", "txt", "csv", "md"];

/// Turns a name the page suggests into a safe `(stem, extension)`: only
/// letters, digits, `-`, `_` and `.` (no folders, no hidden files), at most
/// 80 characters, and an extension from the allow-list.
pub fn safe_file_name(name: &str) -> Option<(String, String)> {
    let (stem, ext) = name.trim().rsplit_once('.')?;
    let ext = ext.to_ascii_lowercase();
    if !EXTENSIONS.contains(&ext.as_str()) {
        return None;
    }
    let mut clean: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '-'
            }
        })
        .take(80)
        .collect();
    // No leading dots (hidden files, `..`) or trailing dots.
    clean = clean.trim_matches(['.', '-']).to_owned();
    if clean.is_empty() {
        clean = "lumen".into();
    }
    Some((clean, ext))
}

/// Writes `stem.ext`, or `stem-1.ext`, `stem-2.ext`… if taken. Never opens an
/// existing file, so a planted symlink can't redirect the write.
pub fn write_new_file(dir: &Path, stem: &str, ext: &str, body: &[u8]) -> std::io::Result<PathBuf> {
    use std::io::Write as _;
    for n in 0..1000 {
        let path = if n == 0 {
            dir.join(format!("{stem}.{ext}"))
        } else {
            dir.join(format!("{stem}-{n}.{ext}"))
        };
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut f) => {
                // A disk that fills up mustn't leave half a file behind.
                if let Err(e) = f.write_all(body).and_then(|()| f.sync_all()) {
                    drop(f);
                    let _ = std::fs::remove_file(&path);
                    return Err(e);
                }
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        format!("too many {stem}.{ext} files already"),
    ))
}

/// Saves an export the page made under a cleaned-up version of its name.
pub fn save_export(dir: &Path, name: &str, body: &[u8]) -> Result<PathBuf, String> {
    if body.len() > MAX_EXPORT {
        return Err("the file is too large".into());
    }
    let (stem, ext) = safe_file_name(name).ok_or("the app can't save that kind of file")?;
    write_new_file(dir, &stem, &ext, body).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_cleaned() {
        let ok = |s: &str| safe_file_name(s).map(|(a, b)| format!("{a}.{b}"));
        assert_eq!(
            ok("lumen-export-2026-11-27.json").as_deref(),
            Some("lumen-export-2026-11-27.json")
        );
        assert_eq!(ok("lumen-rules.JSON").as_deref(), Some("lumen-rules.json"));
        assert_eq!(
            ok("../../etc/passwd.txt").as_deref(),
            Some("etc-passwd.txt")
        );
        assert_eq!(ok("/tmp/x.png").as_deref(), Some("tmp-x.png"));
        assert_eq!(ok("..\\..\\x.png").as_deref(), Some("x.png"));
        assert_eq!(ok(".hidden.json").as_deref(), Some("hidden.json"));
        assert_eq!(ok("…ünïcode….opml").as_deref(), Some("n-code.opml"));
        assert_eq!(ok("....json").as_deref(), Some("lumen.json"));
        assert_eq!(ok(&format!("{}.md", "a".repeat(500))).unwrap().len(), 83);
        for bad in [
            "run.command",
            "x.sh",
            "setup.exe",
            "Lumen.app",
            "noext",
            "x.",
        ] {
            assert!(safe_file_name(bad).is_none(), "{bad}");
        }
        // Spaces around the whole name are trimmed first.
        assert_eq!(ok(" x.json ").as_deref(), Some("x.json"));
    }

    #[test]
    fn exports_never_follow_existing_files() {
        let dir = tempfile::tempdir().unwrap();
        let first = write_new_file(dir.path(), "lumen", "opml", b"a").unwrap();
        assert_eq!(first, dir.path().join("lumen.opml"));
        let second = write_new_file(dir.path(), "lumen", "opml", b"b").unwrap();
        assert_eq!(second, dir.path().join("lumen-1.opml"));
        assert_eq!(std::fs::read(&first).unwrap(), b"a");
        assert_eq!(std::fs::read(&second).unwrap(), b"b");
    }

    #[cfg(unix)]
    #[test]
    fn exports_skip_planted_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("victim");
        std::fs::write(&target, b"keep").unwrap();
        std::os::unix::fs::symlink(&target, dir.path().join("lumen.opml")).unwrap();
        // A dangling link counts as taken too.
        std::os::unix::fs::symlink(dir.path().join("nowhere"), dir.path().join("lumen-1.opml"))
            .unwrap();
        let path = write_new_file(dir.path(), "lumen", "opml", b"new").unwrap();
        assert_eq!(path, dir.path().join("lumen-2.opml"));
        assert_eq!(std::fs::read(&target).unwrap(), b"keep");
        assert!(!dir.path().join("nowhere").exists());
    }

    #[cfg(unix)]
    #[test]
    fn saved_exports_skip_planted_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("victim");
        std::fs::write(&target, b"keep").unwrap();
        std::os::unix::fs::symlink(&target, dir.path().join("lumen-export.json")).unwrap();
        let path = save_export(dir.path(), "lumen-export.json", b"{}").unwrap();
        assert_eq!(path, dir.path().join("lumen-export-1.json"));
        assert_eq!(std::fs::read(&target).unwrap(), b"keep");
        assert_eq!(std::fs::read(&path).unwrap(), b"{}");
    }

    #[test]
    fn refuses_other_types_and_huge_files() {
        let dir = tempfile::tempdir().unwrap();
        assert!(save_export(dir.path(), "evil.command", b"#!/bin/sh").is_err());
        assert!(save_export(dir.path(), "big.json", &vec![b' '; MAX_EXPORT + 1]).is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
