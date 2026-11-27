//! `shell.json` in the app's config folder: which server to use and the
//! shell's own preferences. The device token is never stored here; it lives
//! in the OS keychain (`keychain.rs`).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// The server's origin, e.g. `https://reader.example.com/`.
    pub server_url: Option<String>,
    /// Closing the window hides it to the tray (the unread badge keeps
    /// updating); Quit is in the tray menu.
    pub close_to_tray: bool,
    /// The unread count on the Dock or taskbar icon.
    pub dock_badge: bool,
    /// A system notification for a rule's "notify me" while the window is
    /// hidden or in the background.
    pub notifications: bool,
    /// When the shell last checked for an update by itself (Unix seconds).
    pub last_update_check: Option<u64>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            server_url: None,
            close_to_tray: true,
            dock_badge: true,
            notifications: true,
            last_update_check: None,
        }
    }
}

pub const FILE: &str = "shell.json";

impl Config {
    /// Reads the config; a missing or unreadable file gives the defaults.
    pub fn load(dir: &Path) -> Self {
        std::fs::read_to_string(dir.join(FILE))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    /// Writes atomically (temp file, then rename).
    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let path: PathBuf = dir.join(FILE);
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(tmp, path)
    }
}

/// Normalises what someone typed as their server address to its origin:
/// `https://` is assumed, path and query are dropped. Plain `http://` is
/// accepted only for loopback and private-network hosts (a server on this
/// machine or the LAN); anything on the internet needs TLS, since the device
/// token travels with every request.
pub fn normalize_server_url(raw: &str) -> Result<url::Url, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err("enter your Lumen server's address".into());
    }
    let with_scheme = if raw.contains("://") {
        raw.to_owned()
    } else {
        format!("https://{raw}")
    };
    let u = url::Url::parse(&with_scheme).map_err(|_| "that isn't a web address".to_string())?;
    if !matches!(u.scheme(), "http" | "https") {
        return Err("the address must start with https://".into());
    }
    if !u.username().is_empty() || u.password().is_some() {
        return Err("the address can't contain a user name or password".into());
    }
    let host = u
        .host()
        .ok_or_else(|| "the address needs a host".to_string())?;
    if u.scheme() == "http" && !is_local(&host) {
        return Err("use https:// for a server on the internet".into());
    }
    let mut origin = u.clone();
    origin.set_path("/");
    origin.set_query(None);
    origin.set_fragment(None);
    Ok(origin)
}

fn is_local(host: &url::Host<&str>) -> bool {
    match host {
        url::Host::Domain(d) => {
            let d = d.to_ascii_lowercase();
            d == "localhost"
                || d.ends_with(".localhost")
                || d.ends_with(".local")
                || d.ends_with(".lan")
        }
        url::Host::Ipv4(ip) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        url::Host::Ipv6(ip) => ip.is_loopback() || ip.is_unique_local(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_addresses() {
        let ok = |s: &str| normalize_server_url(s).unwrap().to_string();
        assert_eq!(ok("reader.example.com"), "https://reader.example.com/");
        assert_eq!(
            ok(" https://reader.example.com:8443/app?x=1#y "),
            "https://reader.example.com:8443/"
        );
        assert_eq!(ok("http://localhost:8080"), "http://localhost:8080/");
        assert_eq!(ok("http://192.168.1.20:8080/"), "http://192.168.1.20:8080/");
        assert_eq!(ok("http://nas.local"), "http://nas.local/");
        for bad in [
            "",
            "http://reader.example.com",
            "ftp://reader.example.com",
            "https://me:pw@reader.example.com",
            "https://",
        ] {
            assert!(normalize_server_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn save_and_load() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Config::load(dir.path()), Config::default());
        let c = Config {
            server_url: Some("https://r.example/".into()),
            close_to_tray: false,
            dock_badge: false,
            notifications: false,
            last_update_check: Some(1_700_000_000),
        };
        c.save(dir.path()).unwrap();
        assert_eq!(Config::load(dir.path()), c);
        std::fs::write(dir.path().join(FILE), "not json").unwrap();
        assert_eq!(Config::load(dir.path()), Config::default());
    }

    /// A `shell.json` from before a setting existed keeps the others and
    /// gets that setting's default.
    #[test]
    fn older_files_get_new_defaults() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(FILE),
            r#"{"server_url":"https://r.example/","close_to_tray":false}"#,
        )
        .unwrap();
        let c = Config::load(dir.path());
        assert!(!c.close_to_tray);
        assert!(c.dock_badge && c.notifications);
        assert_eq!(c.last_update_check, None);
    }
}
