//! Saving exports (OPML, the account's data, rules, quote cards) and
//! pictures (the lightbox's Download button) to the Downloads folder. The
//! web view can't download files itself in the desktop app, so it hands the
//! shell the bytes and a suggested name, or a picture's address; the shell
//! picks the folder, cleans the name and never overwrites anything.
//!
//! "Download your data" can be larger than any answer `api_request` passes
//! to the page, so the shell fetches it itself and streams it straight to
//! the file ([`save_account_export`], at most [`MAX_DATA_EXPORT`]).

use std::{
    fs::File,
    io::Write as _,
    path::{Path, PathBuf},
    time::Duration,
};

use reqwest::header;

use crate::connection::{Connection, read_capped};

/// Largest export the page may hand over.
pub const MAX_EXPORT: usize = 64 * 1024 * 1024;

/// File types an export may have. Nothing the system would run when the
/// file is opened (`.command`, `.sh`, `.exe`, `.app`…).
const EXTENSIONS: &[&str] = &["json", "opml", "xml", "png", "txt", "csv", "md"];

/// Largest picture the lightbox's Download button saves (the server passes
/// on originals up to 64 MB).
pub const MAX_IMAGE: usize = 64 * 1024 * 1024;

/// Largest "Download your data" file saved (streamed, never held in memory).
pub const MAX_DATA_EXPORT: u64 = 1024 * 1024 * 1024;

/// Longest the server may pause in the middle of a download.
const STALL: Duration = Duration::from_secs(60);

/// The name of the account's data export when the server suggests none the
/// app can use.
const DATA_EXPORT_STEM: &str = "lumen-export";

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
    if is_windows_device(&clean) {
        clean = format!("{fallback}-{clean}");
    }
    clean
}

/// Is this a name Windows reserves for a device (`CON`, `NUL`, `COM1`…),
/// whatever follows its first dot? Windows opens the device instead of a
/// file in Downloads (`nul.jpg` writes nowhere), so a picture's address or
/// a page's suggestion mustn't name one. Checked on every platform: the
/// file may be copied to Windows later.
fn is_windows_device(stem: &str) -> bool {
    let base = stem.split('.').next().unwrap_or(stem).to_ascii_lowercase();
    match base.as_bytes() {
        b"con" | b"prn" | b"aux" | b"nul" => true,
        [b'c', b'o', b'm', d] | [b'l', b'p', b't', d] => d.is_ascii_digit(),
        _ => false,
    }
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

/// Creates `stem.ext`, or `stem-1.ext`, `stem-2.ext`… if taken. Never opens
/// an existing file, so a planted symlink can't redirect the write. The
/// folder is made if it isn't there (Linux names a Downloads folder in
/// `user-dirs.dirs` that may never have been created), as browsers do.
fn create_new_file(dir: &Path, stem: &str, ext: &str) -> std::io::Result<(File, PathBuf)> {
    std::fs::create_dir_all(dir)?;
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
            Ok(f) => return Ok((f, path)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        format!("too many {stem}.{ext} files already"),
    ))
}

/// Writes `stem.ext` (see [`create_new_file`]).
pub fn write_new_file(dir: &Path, stem: &str, ext: &str, body: &[u8]) -> std::io::Result<PathBuf> {
    let (mut f, path) = create_new_file(dir, stem, ext)?;
    // A disk that fills up mustn't leave half a file behind.
    if let Err(e) = f.write_all(body).and_then(|()| f.sync_all()) {
        drop(f);
        let _ = std::fs::remove_file(&path);
        return Err(e);
    }
    Ok(path)
}

/// Streams an answer's body into a new `stem.ext` (see [`create_new_file`]):
/// at most `max` bytes, and at most [`STALL`] between two pieces. Nothing
/// is left behind if it breaks off or grows too large.
async fn stream_to_new_file(
    dir: &Path,
    stem: &str,
    ext: &str,
    mut resp: reqwest::Response,
    max: u64,
) -> Result<PathBuf, String> {
    const TOO_LARGE: &str = "the file is too large to save";
    if resp.content_length().is_some_and(|n| n > max) {
        return Err(TOO_LARGE.into());
    }
    let (mut f, path) = create_new_file(dir, stem, ext).map_err(|e| e.to_string())?;
    let written = async {
        let mut total: u64 = 0;
        loop {
            let chunk = tokio::time::timeout(STALL, resp.chunk())
                .await
                .map_err(|_| "the server stopped sending the file".to_string())?
                .map_err(|_| "the download broke off".to_string())?;
            let Some(chunk) = chunk else { break };
            total += chunk.len() as u64;
            if total > max {
                return Err(TOO_LARGE.to_string());
            }
            f.write_all(&chunk).map_err(|e| e.to_string())?;
        }
        f.sync_all().map_err(|e| e.to_string())
    }
    .await;
    if let Err(e) = written {
        drop(f);
        let _ = std::fs::remove_file(&path);
        return Err(e);
    }
    Ok(path)
}

/// Saves an export the page made under a cleaned-up version of its name.
pub fn save_export(dir: &Path, name: &str, body: &[u8]) -> Result<PathBuf, String> {
    if body.len() > MAX_EXPORT {
        return Err("the file is too large".into());
    }
    let (stem, ext) = safe_file_name(name).ok_or("the app can't save that kind of file")?;
    write_new_file(dir, &stem, &ext, body).map_err(|e| e.to_string())
}

/// Why "Download your data" wasn't saved.
#[derive(Debug, PartialEq, Eq, serde::Serialize)]
#[serde(untagged)]
pub enum ExportError {
    /// The server said no (`rate_limited`, `hidden_locked`…): its status
    /// and error, for the page to explain in its language.
    Server {
        status: u16,
        error: String,
        message: String,
    },
    /// Anything else, in plain English.
    Other(String),
}

impl From<String> for ExportError {
    fn from(e: String) -> Self {
        Self::Other(e)
    }
}

impl From<&str> for ExportError {
    fn from(e: &str) -> Self {
        Self::Other(e.into())
    }
}

/// The export's file name: the one the server suggests in
/// `Content-Disposition` (`lumen-export-2026-12-02.json`), cleaned like any
/// export's and only as JSON; `lumen-export.json` otherwise.
fn data_export_name(content_disposition: Option<&str>) -> String {
    content_disposition
        .and_then(|v| v.split_once("filename=\""))
        .and_then(|(_, rest)| rest.split_once('"'))
        .and_then(|(name, _)| safe_file_name(name))
        .filter(|(_, ext)| ext == "json")
        .map_or_else(|| DATA_EXPORT_STEM.to_owned(), |(stem, _)| stem)
}

/// "Download your data": fetches `GET /api/v1/account/export` with the
/// device token and streams it into a new JSON file in `dir`, at most
/// [`MAX_DATA_EXPORT`]. Each try counts against the server's few exports an
/// hour, so nothing about the size is left to the page.
pub async fn save_account_export(
    conn: &Connection,
    dir: &Path,
    include_hidden: bool,
) -> Result<PathBuf, ExportError> {
    let path = if include_hidden {
        "/api/v1/account/export?include_hidden=true"
    } else {
        "/api/v1/account/export"
    };
    let resp = conn.get_download(path).await?;
    let status = resp.status();
    if !status.is_success() {
        let body = read_capped(resp, 64 * 1024).await.unwrap_or_default();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
        let text = |key: &str| {
            json.get(key)
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        };
        return Err(ExportError::Server {
            status: status.as_u16(),
            error: text("error").unwrap_or_else(|| "http".into()),
            message: text("message").unwrap_or_default(),
        });
    }
    let json = resp
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| {
            v.split(';')
                .next()
                .is_some_and(|t| t.trim().eq_ignore_ascii_case("application/json"))
        });
    if !json {
        return Err("the server's answer isn't an export".into());
    }
    let stem = data_export_name(
        resp.headers()
            .get(header::CONTENT_DISPOSITION)
            .and_then(|v| v.to_str().ok()),
    );
    Ok(stream_to_new_file(dir, &stem, "json", resp, MAX_DATA_EXPORT).await?)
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

    /// Windows opens a device for these, not a file in Downloads: the save
    /// would "succeed" with nothing on disk.
    #[test]
    fn names_never_name_a_windows_device() {
        let ok = |s: &str| safe_file_name(s).map(|(a, b)| format!("{a}.{b}"));
        assert_eq!(ok("con.json").as_deref(), Some("lumen-con.json"));
        assert_eq!(ok("NUL.txt").as_deref(), Some("lumen-NUL.txt"));
        assert_eq!(ok("aux.final.md").as_deref(), Some("lumen-aux.final.md"));
        assert_eq!(ok("Com1.csv").as_deref(), Some("lumen-Com1.csv"));
        assert_eq!(ok("lpt9.xml").as_deref(), Some("lumen-lpt9.xml"));
        assert_eq!(ok("../prn.png").as_deref(), Some("lumen-prn.png"));
        let stem = |u: &str| image_stem(&url::Url::parse(u).unwrap());
        assert_eq!(stem("https://x.test/a/nul.jpg"), "image-nul");
        assert_eq!(stem("https://x.test/CON"), "image-CON");
        // Look-alikes are ordinary names.
        for fine in [
            "console.json",
            "nullable.json",
            "com.json",
            "com10.json",
            "auxx.md",
        ] {
            assert_eq!(ok(fine).as_deref(), Some(fine));
        }
        assert_eq!(
            data_export_name(Some("attachment; filename=\"aux.json\"")),
            "lumen-aux"
        );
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

    /// A Downloads folder the system names but nobody made yet.
    #[test]
    fn a_missing_downloads_folder_is_made() {
        let home = tempfile::tempdir().unwrap();
        let downloads = home.path().join("Downloads");
        let path = save_export(&downloads, "lumen-rules.json", b"{}").unwrap();
        assert_eq!(path, downloads.join("lumen-rules.json"));
        assert_eq!(std::fs::read(&path).unwrap(), b"{}");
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

    mod account_export {
        use std::sync::Arc;

        use wiremock::{
            Mock, MockServer, ResponseTemplate,
            matchers::{header as has_header, method, path, query_param},
        };

        use super::*;
        use crate::{
            connection::{http_client, origin},
            keychain::{MemoryStore, TokenStore},
        };

        fn signed_in(server: &MockServer) -> Connection {
            let base = url::Url::parse(&format!("{}/", server.uri())).unwrap();
            let store = Arc::new(MemoryStore::default());
            store.set(&origin(&base), "lmn_kept").unwrap();
            Connection::new(base, http_client(), store)
        }

        fn export(body: Vec<u8>) -> ResponseTemplate {
            ResponseTemplate::new(200)
                .insert_header("content-type", "application/json")
                .insert_header(
                    "content-disposition",
                    "attachment; filename=\"lumen-export-2026-12-02.json\"",
                )
                .set_body_bytes(body)
        }

        /// Larger than anything `api_request` passes to the page (lu-9cp):
        /// streamed to the file with the token, under the server's name.
        #[tokio::test]
        async fn large_exports_stream_to_downloads() {
            let server = MockServer::start().await;
            let mut body = b"{\"format\":\"lumen-export\",\"pad\":\"".to_vec();
            body.resize(40 * 1024 * 1024, b'x');
            body.extend_from_slice(b"\"}");
            Mock::given(method("GET"))
                .and(path("/api/v1/account/export"))
                .and(has_header("authorization", "Bearer lmn_kept"))
                .respond_with(export(body.clone()))
                .expect(1)
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            let saved = save_account_export(&signed_in(&server), dir.path(), false)
                .await
                .unwrap();
            assert_eq!(saved, dir.path().join("lumen-export-2026-12-02.json"));
            assert!(std::fs::read(&saved).unwrap() == body);
        }

        #[tokio::test]
        async fn hidden_feeds_are_asked_for_and_files_never_overwritten() {
            let server = MockServer::start().await;
            Mock::given(path("/api/v1/account/export"))
                .and(query_param("include_hidden", "true"))
                .respond_with(export(b"{}".to_vec()))
                .expect(1)
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("lumen-export-2026-12-02.json"), b"keep").unwrap();
            let saved = save_account_export(&signed_in(&server), dir.path(), true)
                .await
                .unwrap();
            assert_eq!(saved, dir.path().join("lumen-export-2026-12-02-1.json"));
            assert_eq!(
                std::fs::read(dir.path().join("lumen-export-2026-12-02.json")).unwrap(),
                b"keep"
            );
        }

        /// The server's refusal reaches the page as it is, so it can say
        /// "try again later" in its language; no file is made.
        #[tokio::test]
        async fn refusals_come_back_with_the_servers_error() {
            let server = MockServer::start().await;
            Mock::given(path("/api/v1/account/export"))
                .respond_with(ResponseTemplate::new(429).set_body_json(serde_json::json!({
                    "error": "rate_limited",
                    "message": "try again later",
                })))
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            let err = save_account_export(&signed_in(&server), dir.path(), false)
                .await
                .unwrap_err();
            assert_eq!(
                err,
                ExportError::Server {
                    status: 429,
                    error: "rate_limited".into(),
                    message: "try again later".into(),
                }
            );
            assert_eq!(
                serde_json::to_value(&err).unwrap(),
                serde_json::json!({"status": 429, "error": "rate_limited", "message": "try again later"})
            );
            assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
        }

        #[tokio::test]
        async fn only_json_is_saved() {
            let server = MockServer::start().await;
            Mock::given(path("/api/v1/account/export"))
                .respond_with(
                    ResponseTemplate::new(200)
                        .insert_header("content-type", "text/html")
                        .set_body_string("<script>"),
                )
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            assert!(
                save_account_export(&signed_in(&server), dir.path(), false)
                    .await
                    .is_err()
            );
            assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
        }

        #[tokio::test]
        async fn signed_out_sends_nothing() {
            let server = MockServer::start().await;
            Mock::given(wiremock::matchers::any())
                .respond_with(ResponseTemplate::new(200))
                .expect(0)
                .mount(&server)
                .await;
            let conn = signed_in(&server);
            conn.forget_token().await;
            let dir = tempfile::tempdir().unwrap();
            assert!(save_account_export(&conn, dir.path(), false).await.is_err());
        }

        /// Over the cap, whether announced or not: refused, nothing left.
        #[tokio::test]
        async fn oversized_downloads_leave_nothing_behind() {
            let server = MockServer::start().await;
            Mock::given(path("/api/v1/account/export"))
                .respond_with(export(vec![b' '; 4096]))
                .mount(&server)
                .await;
            let conn = signed_in(&server);
            let dir = tempfile::tempdir().unwrap();
            for max in [100, 4095] {
                let resp = conn.get_download("/api/v1/account/export").await.unwrap();
                let err = stream_to_new_file(dir.path(), "x", "json", resp, max)
                    .await
                    .unwrap_err();
                assert!(err.contains("too large"), "{err}");
            }
            assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
            let resp = conn.get_download("/api/v1/account/export").await.unwrap();
            let saved = stream_to_new_file(dir.path(), "x", "json", resp, 4096)
                .await
                .unwrap();
            assert_eq!(std::fs::metadata(saved).unwrap().len(), 4096);
        }

        #[test]
        fn export_names_are_the_servers_cleaned_json_ones() {
            let name = |v: &str| data_export_name(Some(v));
            assert_eq!(
                name("attachment; filename=\"lumen-export-2026-12-02.json\""),
                "lumen-export-2026-12-02"
            );
            assert_eq!(name("attachment; filename=\"../../.ssh/x.json\""), "ssh-x");
            for other in [
                "attachment; filename=\"run.command\"",
                "attachment; filename=\"x.opml\"",
                "attachment",
                "attachment; filename=\"x.json",
                "",
            ] {
                assert_eq!(name(other), "lumen-export", "{other}");
            }
            assert_eq!(data_export_name(None), "lumen-export");
        }
    }
}
