//! Where the CLI keeps its sign-in, and how flags, environment variables and
//! the config file combine.
//!
//! Precedence for the server: `--server` > `LUMEN_SERVER` > config file >
//! [`DEFAULT_SERVER`]. For the token: `LUMEN_TOKEN` > config file, and the
//! file's token is only used against the server it was issued by, so
//! `--server` pointed elsewhere never leaks it.

use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

pub const DEFAULT_SERVER: &str = "http://127.0.0.1:8420";

/// What `lumen login` writes to `cli.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredConfig {
    pub server: String,
    pub token: String,
}

/// The server and token a command runs with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub server: String,
    pub token: Option<String>,
}

/// Which platform convention to use for the config directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    /// Linux and other Unixes: `$XDG_CONFIG_HOME` or `~/.config`.
    Unix,
    /// `~/Library/Application Support`.
    MacOs,
    /// `%APPDATA%`.
    Windows,
}

impl Os {
    pub fn current() -> Self {
        if cfg!(target_os = "macos") {
            Os::MacOs
        } else if cfg!(windows) {
            Os::Windows
        } else {
            Os::Unix
        }
    }
}

/// Reads an environment variable from the real process environment.
pub fn process_env(key: &str) -> Option<String> {
    std::env::var(key).ok()
}

/// `<config dir>/lumen/cli.json`, or `LUMEN_CONFIG` when set. `None` when no
/// home directory can be found.
pub fn config_path_with(os: Os, env: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let get = |k: &str| env(k).filter(|v| !v.trim().is_empty());
    if let Some(p) = get("LUMEN_CONFIG") {
        return Some(PathBuf::from(p));
    }
    let base = match os {
        Os::Windows => PathBuf::from(get("APPDATA")?),
        Os::MacOs => PathBuf::from(get("HOME")?).join("Library/Application Support"),
        Os::Unix => match get("XDG_CONFIG_HOME") {
            // The XDG spec says relative paths are invalid and must be ignored.
            // Unix rules, not the host's: `Path::is_absolute` says no to
            // `/cfg` on Windows, where these paths are only ever simulated.
            Some(x) if x.starts_with('/') => PathBuf::from(x),
            _ => PathBuf::from(get("HOME")?).join(".config"),
        },
    };
    Some(base.join("lumen").join("cli.json"))
}

pub fn config_path() -> Option<PathBuf> {
    config_path_with(Os::current(), &process_env)
}

/// `http://host:8420/` and `http://host:8420` are the same server.
pub fn normalize_server(s: &str) -> String {
    s.trim().trim_end_matches('/').to_string()
}

/// Combine `--server`, the environment and the stored config.
pub fn resolve(
    flag_server: Option<&str>,
    env: &dyn Fn(&str) -> Option<String>,
    stored: Option<&StoredConfig>,
) -> Settings {
    let get = |k: &str| env(k).filter(|v| !v.trim().is_empty());
    let server = flag_server
        .map(str::to_string)
        .or_else(|| get("LUMEN_SERVER"))
        .or_else(|| stored.map(|c| c.server.clone()))
        .unwrap_or_else(|| DEFAULT_SERVER.to_string());
    let server = normalize_server(&server);
    let token = get("LUMEN_TOKEN")
        .map(|t| t.trim().to_string())
        .or_else(|| {
            stored
                .filter(|c| normalize_server(&c.server) == server)
                .map(|c| c.token.clone())
        });
    Settings { server, token }
}

/// The stored config, or `None` if there is no file yet.
pub fn load(path: &Path) -> Result<Option<StoredConfig>> {
    match fs::read_to_string(path) {
        Ok(s) => serde_json::from_str(&s)
            .map(Some)
            .with_context(|| format!("{} is not a valid Lumen CLI config", path.display())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("could not read {}", path.display())),
    }
}

/// Write the config, readable only by the current user on Unix.
pub fn save(path: &Path, cfg: &StoredConfig) -> Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).with_context(|| format!("could not create {}", dir.display()))?;
    }
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts
        .open(path)
        .with_context(|| format!("could not write {}", path.display()))?;
    // An existing file keeps its old mode on open; tighten it.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        f.set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    let body = serde_json::to_string_pretty(cfg)?;
    f.write_all(body.as_bytes())?;
    f.write_all(b"\n")?;
    Ok(())
}

/// Remove the config file. Returns whether there was one.
pub fn delete(path: &Path) -> Result<bool> {
    match fs::remove_file(path) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e).with_context(|| format!("could not remove {}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let m: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |k| m.get(k).cloned()
    }

    #[test]
    fn config_path_per_platform() {
        let e = env(&[
            ("HOME", "/home/me"),
            ("APPDATA", r"C:\Users\me\AppData\Roaming"),
        ]);
        assert_eq!(
            config_path_with(Os::Unix, &e).unwrap(),
            PathBuf::from("/home/me/.config/lumen/cli.json")
        );
        assert_eq!(
            config_path_with(Os::MacOs, &e).unwrap(),
            PathBuf::from("/home/me/Library/Application Support/lumen/cli.json")
        );
        assert_eq!(
            config_path_with(Os::Windows, &e).unwrap(),
            PathBuf::from(r"C:\Users\me\AppData\Roaming")
                .join("lumen")
                .join("cli.json")
        );
    }

    #[test]
    fn xdg_config_home_wins_when_absolute() {
        let e = env(&[("HOME", "/home/me"), ("XDG_CONFIG_HOME", "/cfg")]);
        assert_eq!(
            config_path_with(Os::Unix, &e).unwrap(),
            PathBuf::from("/cfg/lumen/cli.json")
        );
        let e = env(&[("HOME", "/home/me"), ("XDG_CONFIG_HOME", "relative")]);
        assert_eq!(
            config_path_with(Os::Unix, &e).unwrap(),
            PathBuf::from("/home/me/.config/lumen/cli.json")
        );
        // XDG only applies on Linux-style systems.
        let e = env(&[("HOME", "/Users/me"), ("XDG_CONFIG_HOME", "/cfg")]);
        assert_eq!(
            config_path_with(Os::MacOs, &e).unwrap(),
            PathBuf::from("/Users/me/Library/Application Support/lumen/cli.json")
        );
    }

    #[test]
    fn lumen_config_overrides_and_missing_home_is_none() {
        let e = env(&[("LUMEN_CONFIG", "/tmp/x.json"), ("HOME", "/home/me")]);
        assert_eq!(
            config_path_with(Os::Unix, &e).unwrap(),
            PathBuf::from("/tmp/x.json")
        );
        assert_eq!(config_path_with(Os::Unix, &env(&[])), None);
        assert_eq!(config_path_with(Os::Windows, &env(&[("HOME", "/h")])), None);
        assert_eq!(config_path_with(Os::Unix, &env(&[("HOME", "")])), None);
    }

    fn stored(server: &str, token: &str) -> StoredConfig {
        StoredConfig {
            server: server.into(),
            token: token.into(),
        }
    }

    #[test]
    fn defaults_without_anything() {
        let s = resolve(None, &env(&[]), None);
        assert_eq!(
            s,
            Settings {
                server: DEFAULT_SERVER.into(),
                token: None
            }
        );
    }

    #[test]
    fn file_is_used_when_nothing_overrides_it() {
        let c = stored("https://rss.example/", "lmn_file");
        let s = resolve(None, &env(&[]), Some(&c));
        assert_eq!(s.server, "https://rss.example");
        assert_eq!(s.token.as_deref(), Some("lmn_file"));
    }

    #[test]
    fn env_overrides_file_and_flag_overrides_env() {
        let c = stored("https://rss.example", "lmn_file");
        let e = env(&[
            ("LUMEN_SERVER", "https://env.example"),
            ("LUMEN_TOKEN", "lmn_env"),
        ]);
        let s = resolve(None, &e, Some(&c));
        assert_eq!(s.server, "https://env.example");
        assert_eq!(s.token.as_deref(), Some("lmn_env"));

        let s = resolve(Some("http://flag.example:1/"), &e, Some(&c));
        assert_eq!(s.server, "http://flag.example:1");
        assert_eq!(s.token.as_deref(), Some("lmn_env"));
    }

    #[test]
    fn stored_token_stays_with_its_server() {
        let c = stored("https://rss.example", "lmn_file");
        let s = resolve(Some("https://other.example"), &env(&[]), Some(&c));
        assert_eq!(s.token, None);
        let s = resolve(
            None,
            &env(&[("LUMEN_SERVER", "https://other.example")]),
            Some(&c),
        );
        assert_eq!(s.token, None);
        // Same server, different spelling.
        let s = resolve(Some("https://rss.example/"), &env(&[]), Some(&c));
        assert_eq!(s.token.as_deref(), Some("lmn_file"));
    }

    #[test]
    fn empty_env_vars_are_ignored() {
        let c = stored("https://rss.example", "lmn_file");
        let e = env(&[("LUMEN_SERVER", ""), ("LUMEN_TOKEN", "  ")]);
        let s = resolve(None, &e, Some(&c));
        assert_eq!(s.server, "https://rss.example");
        assert_eq!(s.token.as_deref(), Some("lmn_file"));
    }

    #[test]
    fn save_load_delete_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested/lumen/cli.json");
        assert_eq!(load(&path).unwrap(), None);
        let c = stored("http://127.0.0.1:8420", "lmn_abc");
        save(&path, &c).unwrap();
        assert_eq!(load(&path).unwrap(), Some(c));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        assert!(delete(&path).unwrap());
        assert!(!delete(&path).unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn save_tightens_an_existing_file() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cli.json");
        fs::write(&path, "{}").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        save(&path, &stored("http://s", "t")).unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    #[test]
    fn corrupt_file_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cli.json");
        fs::write(&path, "not json").unwrap();
        assert!(load(&path).is_err());
    }
}
