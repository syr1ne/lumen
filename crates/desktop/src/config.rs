//! `desktop.json` in the app's config folder: the mode, the server address
//! and per-computer preferences.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// The built-in server, data on this computer.
    Local,
    /// A Lumen server elsewhere.
    Remote,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DesktopConfig {
    #[serde(default)]
    pub mode: Option<Mode>,
    #[serde(default)]
    pub server_url: Option<String>,
    /// The built-in server's port, kept so the page's origin stays the same.
    #[serde(default)]
    pub port: Option<u16>,
    #[serde(default)]
    pub close_to_tray: bool,
}

fn path(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_config_dir()
        .ok()
        .map(|d| d.join("desktop.json"))
}

impl DesktopConfig {
    pub fn load(app: &AppHandle) -> Self {
        path(app)
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, app: &AppHandle) {
        let Some(p) = path(app) else { return };
        let write = || -> std::io::Result<()> {
            if let Some(dir) = p.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let tmp = p.with_extension("json.tmp");
            std::fs::write(&tmp, serde_json::to_vec_pretty(self).unwrap_or_default())?;
            std::fs::rename(&tmp, &p)
        };
        if let Err(e) = write() {
            tracing::warn!(error = %e, path = %p.display(), "couldn't save the desktop settings");
        }
    }
}

/// A server address as typed (`rss.example.com`, `https://…/`) to the
/// server's root URL.
pub fn normalize_server_url(raw: &str) -> Result<url::Url, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err("enter the server's address".into());
    }
    let with_scheme = if raw.contains("://") {
        raw.to_string()
    } else {
        format!("https://{raw}")
    };
    let mut u =
        url::Url::parse(&with_scheme).map_err(|_| "that isn't a web address".to_string())?;
    if !matches!(u.scheme(), "http" | "https") || u.host_str().is_none() {
        return Err("the address must start with https:// or http://".into());
    }
    u.set_path("/");
    u.set_query(None);
    u.set_fragment(None);
    Ok(u)
}

/// Make sure a Lumen server answers at `u`.
pub async fn check_server(u: &url::Url) -> Result<(), String> {
    let health = u.join("api/health").map_err(|e| e.to_string())?;
    let resp = reqwest::Client::new()
        .get(health)
        .timeout(std::time::Duration::from_secs(10))
        .send()
        .await
        .map_err(|e| {
            format!(
                "couldn't reach {}: {e}",
                u.host_str().unwrap_or("the server")
            )
        })?;
    let ok = resp.status().is_success()
        && resp
            .json::<serde_json::Value>()
            .await
            .ok()
            .is_some_and(|v| v["status"] == "ok");
    if !ok {
        return Err(format!(
            "{} doesn't look like a Lumen server",
            u.host_str().unwrap_or("that address")
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_addresses() {
        assert_eq!(
            normalize_server_url(" rss.example.com ").unwrap().as_str(),
            "https://rss.example.com/"
        );
        assert_eq!(
            normalize_server_url("http://10.0.0.2:8420/some/page?x#y")
                .unwrap()
                .as_str(),
            "http://10.0.0.2:8420/"
        );
        assert!(normalize_server_url("").is_err());
        assert!(normalize_server_url("ftp://example.com").is_err());
        assert!(normalize_server_url("file:///etc/passwd").is_err());
    }
}
