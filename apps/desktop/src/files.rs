//! Saving exports (OPML, the account's data, rules, quote cards) and
//! pictures (the lightbox's Download button) to the Downloads folder. The
//! web view can't download files itself in the desktop app, so it hands the
//! shell the bytes and a suggested name, or a picture's address; the shell
//! picks the folder, cleans the name and never overwrites anything.

use std::path::{Path, PathBuf};

/// Largest export the page may hand over.
pub const MAX_EXPORT: usize = 64 * 1024 * 1024;

/// File types an export may have. Nothing the system would run when the
/// file is opened (`.command`, `.sh`, `.exe`, `.app`…).
const EXTENSIONS: &[&str] = &["json", "opml", "xml", "png", "txt", "csv", "md"];

/// Largest picture the lightbox's Download button saves (the server passes
/// on originals up to 64 MB).
pub const MAX_IMAGE: usize = 64 * 1024 * 1024;

/// Turns a name the page suggests into a safe `(stem, extension)`: only
/// letters, digits, `-`, `_` and `.` (no folders, no hidden files), at most
/// 80 characters, and an extension from the allow-list.
pub fn safe_file_name(name: &str) -> Option<(String, String)> {
    let (stem, ext) = name.trim().rsplit_once('.')?;
    let ext = ext.to_ascii_lowercase();
    if !EXTENSIONS.contains(&ext.as_str()) {
        return None;
    }
    Some((clean_stem(stem, "lumen"), ext))
}

/// A file name without its extension, made safe (see [`safe_file_name`]);
/// `fallback` when nothing is left.
fn clean_stem(stem: &str, fallback: &str) -> String {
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
        clean = fallback.into();
    }
    clean
}

/// A raster picture's extension, read from its first bytes (never from what
/// a server says it is): JPEG, PNG, GIF, WebP, AVIF or BMP. `None` for
/// anything else (SVG, HTML, a script…).
pub fn image_extension(body: &[u8]) -> Option<&'static str> {
    let at = |i: usize, sig: &[u8]| body.get(i..i + sig.len()) == Some(sig);
    Some(if at(0, b"\xff\xd8\xff") {
        "jpg"
    } else if at(0, b"\x89PNG\r\n\x1a\n") {
        "png"
    } else if at(0, b"GIF87a") || at(0, b"GIF89a") {
        "gif"
    } else if at(0, b"RIFF") && at(8, b"WEBP") {
        "webp"
    } else if at(4, b"ftypavif") || at(4, b"ftypavis") {
        "avif"
    } else if at(0, b"BM") && at(6, &[0; 4]) {
        "bmp"
    } else {
        return None;
    })
}

/// The name a saved picture gets: its address's last part without the
/// extension, decoded and made safe like an export's ("image" if nothing is
/// left).
pub fn image_stem(url: &url::Url) -> String {
    let last = url
        .path_segments()
        .and_then(|mut s| s.next_back())
        .unwrap_or_default();
    let decoded = percent_encoding::percent_decode_str(last).decode_utf8_lossy();
    // The extension, if it looks like one (the saved file gets its own).
    let stem = match decoded.rsplit_once('.') {
        Some((stem, ext))
            if (1..=10).contains(&ext.len()) && ext.bytes().all(|b| b.is_ascii_alphanumeric()) =>
        {
            stem
        }
        _ => &decoded,
    };
    clean_stem(stem, "image")
}

/// Saves a picture's original under its address's name, with the extension
/// its bytes show. Raster pictures only, at most [`MAX_IMAGE`].
pub fn save_image(dir: &Path, url: &url::Url, body: &[u8]) -> Result<PathBuf, String> {
    if body.len() > MAX_IMAGE {
        return Err("the picture is too large".into());
    }
    let ext = image_extension(body).ok_or("that isn't a picture the app can save")?;
    write_new_file(dir, &image_stem(url), ext, body).map_err(|e| e.to_string())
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

    const JPEG: &[u8] = &[0xff, 0xd8, 0xff, 0xe0, 0, 0x10, b'J', b'F', b'I', b'F'];

    #[test]
    fn picture_types_come_from_their_bytes() {
        assert_eq!(image_extension(JPEG), Some("jpg"));
        assert_eq!(
            image_extension(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"),
            Some("png")
        );
        assert_eq!(image_extension(b"GIF89a\x01\0\x01\0"), Some("gif"));
        assert_eq!(image_extension(b"GIF87a\x01\0\x01\0"), Some("gif"));
        assert_eq!(image_extension(b"RIFF\x24\0\0\0WEBPVP8 "), Some("webp"));
        assert_eq!(image_extension(b"\0\0\0\x1cftypavif\0\0"), Some("avif"));
        assert_eq!(image_extension(b"\0\0\0\x1cftypavis\0\0"), Some("avif"));
        assert_eq!(
            image_extension(b"BM\x36\0\x0c\0\0\0\0\0\x36\0"),
            Some("bmp")
        );
        for bad in [
            &b"<svg xmlns='http://www.w3.org/2000/svg'><script>"[..],
            b"<!doctype html><script>alert(1)</script>",
            b"#!/bin/sh\nrm -rf ~",
            b"MZ\x90\0\x03\0\0\0",
            b"\xca\xfe\xba\xbe",
            b"PK\x03\x04",
            b"RIFF\x24\0\0\0WAVEfmt ",
            b"\0\0\0\x18ftypmp42",
            b"BMW is a car",
            b"\xff\xd8",
            b"",
        ] {
            assert_eq!(image_extension(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn picture_names_come_from_their_address() {
        let stem = |u: &str| image_stem(&url::Url::parse(u).unwrap());
        assert_eq!(
            stem("https://www.nasa.gov/wp-content/uploads/2026/11/iss075e0274930orig.jpg?w=2"),
            "iss075e0274930orig"
        );
        assert_eq!(
            stem("https://x.test/a/photo%20one.final.png"),
            "photo-one.final"
        );
        assert_eq!(
            stem("https://x.test/..%2F..%2F.ssh%2Fauthorized_keys"),
            "ssh-authorized_keys"
        );
        assert_eq!(stem("https://x.test/%2e%2e"), "image");
        assert_eq!(stem("https://x.test/"), "image");
        assert_eq!(stem("https://x.test/caf%C3%A9.jpg"), "caf");
        assert_eq!(stem("https://x.test/a%00b.jpg"), "a-b");
        assert!(stem(&format!("https://x.test/{}.jpg", "a".repeat(500))).len() <= 80);
    }

    #[test]
    fn pictures_are_saved_with_the_type_their_bytes_show() {
        let dir = tempfile::tempdir().unwrap();
        let url = url::Url::parse("https://cdn.example/photos/sunset.png").unwrap();
        // The address says PNG; the bytes say JPEG.
        let path = save_image(dir.path(), &url, JPEG).unwrap();
        assert_eq!(path, dir.path().join("sunset.jpg"));
        assert_eq!(std::fs::read(&path).unwrap(), JPEG);
        // Never over an existing file.
        let again = save_image(dir.path(), &url, JPEG).unwrap();
        assert_eq!(again, dir.path().join("sunset-1.jpg"));
        assert_eq!(std::fs::read(&path).unwrap(), JPEG);
        // An address that tries to name the file something to run.
        let url = url::Url::parse("https://cdn.example/run.command").unwrap();
        assert_eq!(
            save_image(dir.path(), &url, JPEG).unwrap(),
            dir.path().join("run.jpg")
        );
    }

    #[test]
    fn refuses_what_isnt_a_picture_and_huge_pictures() {
        let dir = tempfile::tempdir().unwrap();
        let url = url::Url::parse("https://cdn.example/x.jpg").unwrap();
        assert!(save_image(dir.path(), &url, b"<svg><script>").is_err());
        assert!(save_image(dir.path(), &url, b"#!/bin/sh").is_err());
        let mut big = JPEG.to_vec();
        big.resize(MAX_IMAGE + 1, 0);
        assert!(save_image(dir.path(), &url, &big).is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[cfg(unix)]
    #[test]
    fn saved_pictures_skip_planted_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("victim");
        std::fs::write(&target, b"keep").unwrap();
        std::os::unix::fs::symlink(&target, dir.path().join("photo.jpg")).unwrap();
        let url = url::Url::parse("https://cdn.example/photo.jpg").unwrap();
        let path = save_image(dir.path(), &url, JPEG).unwrap();
        assert_eq!(path, dir.path().join("photo-1.jpg"));
        assert_eq!(std::fs::read(&target).unwrap(), b"keep");
    }

    #[test]
    fn refuses_other_types_and_huge_files() {
        let dir = tempfile::tempdir().unwrap();
        assert!(save_export(dir.path(), "evil.command", b"#!/bin/sh").is_err());
        assert!(save_export(dir.path(), "big.json", &vec![b' '; MAX_EXPORT + 1]).is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
