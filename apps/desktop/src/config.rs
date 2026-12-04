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
    /// The saved server, if the app may still use it: an address saved by
    /// an older version over plain `http://` to another computer is refused
    /// (with [`NEEDS_HTTPS`]) and kept as it is, for the page to show.
    pub fn server(&self) -> Result<Option<url::Url>, String> {
        self.server_url
            .as_deref()
            .map(normalize_server_url)
            .transpose()
    }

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

/// Why a server address was refused: plain `http://` to another computer.
/// The page shows its own text for it (the locales' `connect.needs_https`).
pub const NEEDS_HTTPS: &str = "needs_https";

/// Normalises what someone typed as their server address to its origin:
/// `https://` is assumed, path and query are dropped. Plain `http://` is
/// accepted only for this computer (`localhost`, `127.0.0.0/8`, `::1`):
/// the device token and the password travel with the requests, and on a
/// network, the LAN too, whoever answers at that address would get them
/// (lu-2ly). A server on the LAN needs TLS (a reverse proxy, say).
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
    if u.host().is_none() {
        return Err("the address needs a host".into());
    }
    if !is_secure(&u) {
        return Err(NEEDS_HTTPS.into());
    }
    let mut origin = u.clone();
    origin.set_path("/");
    origin.set_query(None);
    origin.set_fragment(None);
    Ok(origin)
}

/// May requests to this server carry the device token or a password?
/// `https://`, or plain `http://` to this computer only.
pub fn is_secure(u: &url::Url) -> bool {
    match u.scheme() {
        "https" => true,
        "http" => u.host().is_some_and(|h| is_loopback(&h)),
        _ => false,
    }
}

/// This computer: `localhost`, `127.0.0.0/8` or `::1`. Not `.local` or
/// `.lan` names, nor private addresses: those are other machines.
fn is_loopback(host: &url::Host<&str>) -> bool {
    match host {
        url::Host::Domain(d) => d.eq_ignore_ascii_case("localhost"),
        url::Host::Ipv4(ip) => ip.is_loopback(),
        url::Host::Ipv6(ip) => ip.is_loopback(),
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
        assert_eq!(ok("https://nas.local"), "https://nas.local/");
        assert_eq!(
            ok("https://192.168.1.20:8443/"),
            "https://192.168.1.20:8443/"
        );
        for bad in [
            "",
            "ftp://reader.example.com",
            "https://me:pw@reader.example.com",
            "https://",
        ] {
            assert!(normalize_server_url(bad).is_err(), "{bad}");
        }
    }

    /// Plain `http://` only to this computer (lu-2ly).
    #[test]
    fn plain_http_only_on_this_computer() {
        let ok = |s: &str| normalize_server_url(s).unwrap().to_string();
        assert_eq!(ok("http://localhost:8080"), "http://localhost:8080/");
        assert_eq!(ok("http://LOCALHOST:8080/x"), "http://localhost:8080/");
        assert_eq!(ok("http://127.0.0.1:8080"), "http://127.0.0.1:8080/");
        assert_eq!(ok("http://127.8.9.10"), "http://127.8.9.10/");
        assert_eq!(ok("http://[::1]:8080"), "http://[::1]:8080/");
        for other_machine in [
            "http://reader.example.com",
            "http://192.168.1.20:8080/",
            "http://10.0.0.5",
            "http://172.16.0.1",
            "http://169.254.1.1",
            "http://100.64.0.1",
            "http://nas.local",
            "http://nas.lan:8080",
            "http://reader.localhost",
            "http://localhost.example.com",
            "http://0.0.0.0:8080",
            "http://[fd00::1]",
            "http://[fe80::1]",
            "http://[::ffff:127.0.0.1]",
            "http://[::]",
        ] {
            assert_eq!(
                normalize_server_url(other_machine).unwrap_err(),
                NEEDS_HTTPS,
                "{other_machine}"
            );
        }
    }

    /// An address an older version saved is refused, not used, and kept.
    #[test]
    fn saved_plain_http_lan_servers_are_refused() {
        let with = |u: &str| Config {
            server_url: Some(u.into()),
            ..Config::default()
        };
        assert_eq!(Config::default().server(), Ok(None));
        assert_eq!(
            with("https://r.example/")
                .server()
                .unwrap()
                .unwrap()
                .as_str(),
            "https://r.example/"
        );
        assert!(with("http://localhost:8080/").server().unwrap().is_some());
        let lan = with("http://192.168.1.20:8080/");
        assert_eq!(lan.server(), Err(NEEDS_HTTPS.into()));
        assert_eq!(lan.server_url.as_deref(), Some("http://192.168.1.20:8080/"));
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
