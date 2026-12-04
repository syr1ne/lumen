//! Configuration: environment variables, optionally on top of a TOML file.
//!
//! The file is read from `LUMEN_CONFIG` when set. Every setting can also be
//! given as an environment variable, which wins over the file. Only
//! `DATABASE_URL` is required.

use std::{net::SocketAddr, path::PathBuf};

use lumen_api::fetch_settings::{
    ImageCacheSize, MAX_INTERVAL_SECS, MAX_RETENTION_DAYS, Outbound, RefreshIntervals, Retention,
    ServerDefaults,
};
use lumen_core::{FetchSettings, PrivateNetworks, RsshubInstance, RsshubSettings};
use serde::Deserialize;

/// The image cache's size when none is configured: thumbnails are small,
/// and grids load from it.
pub const DEFAULT_IMAGE_CACHE_MB: u32 = 1024;

/// Everything the server reads at startup. `Debug` leaves the secrets
/// out (the database password, the RSSHub key, the VAPID private key).
#[derive(Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// `postgres://user:password@host:port/database` (`DATABASE_URL`).
    pub database_url: String,
    /// Connections in the pool (`DATABASE_MAX_CONNECTIONS`).
    pub database_max_connections: u32,
    /// Address to listen on (`LUMEN_LISTEN`).
    pub listen: SocketAddr,
    /// The URL people reach the server at, e.g. `https://reader.example.com`
    /// (`LUMEN_PUBLIC_URL`). An https URL makes cookies `Secure`.
    pub public_url: Option<url::Url>,
    /// Trust `X-Forwarded-For` / `X-Forwarded-Proto` from a reverse proxy
    /// (`LUMEN_TRUST_PROXY`). Only enable behind a proxy that sets them.
    pub trust_proxy: bool,
    /// Where the reverse proxy connects from (`LUMEN_TRUSTED_PROXIES`,
    /// comma-separated addresses or ranges); forwarded headers from other
    /// peers are ignored. Empty: loopback and private networks.
    pub trusted_proxies: Vec<String>,
    /// The web client's built files to serve at `/` (`LUMEN_WEB_DIR`).
    pub web_dir: Option<PathBuf>,
    /// Loopback and private networks: `auto` (refused once the server has
    /// two accounts), `block` or `allow` (`BLOCK_PRIVATE_NETWORKS`:
    /// true / false / unset).
    pub private_networks: PrivateNetworks,
    /// Host names that may resolve to private addresses, e.g. a feed server
    /// on the LAN (`ALLOWED_PRIVATE_HOSTS`, comma-separated).
    pub allowed_private_hosts: Vec<String>,
    /// The RSSHub instance for `rsshub://` feeds (`RSSHUB_URL`); none
    /// disables them.
    pub rsshub_url: Option<String>,
    /// Its access key, if it needs one (`RSSHUB_KEY`).
    pub rsshub_key: Option<String>,
    /// More instances, tried in order when the first one fails
    /// (`RSSHUB_FALLBACKS`, comma-separated addresses without keys).
    pub rsshub_fallbacks: Vec<String>,
    /// Outbound request timeout in seconds (`FETCH_TIMEOUT_SECS`).
    pub fetch_timeout_secs: u64,
    /// `User-Agent` for outbound requests (`FETCH_USER_AGENT`).
    pub fetch_user_agent: Option<String>,
    /// Proxy for outbound requests (`FETCH_PROXY`). Note: a proxy resolves
    /// host names itself, so only IP-literal SSRF checks apply through it.
    pub fetch_proxy: Option<String>,
    /// Feeds fetched at once (`FETCH_WORKERS`).
    pub fetch_workers: usize,
    /// Feeds fetched at once from one host (`FETCH_PER_HOST`).
    pub fetch_per_host: usize,
    /// Refresh interval bounds and default, in seconds
    /// (`REFRESH_MIN_SECS`, `REFRESH_DEFAULT_SECS`, `REFRESH_MAX_SECS`).
    pub refresh_min_secs: i64,
    pub refresh_default_secs: i64,
    pub refresh_max_secs: i64,
    /// Delete read entries older than this many days; 0 keeps everything
    /// (`RETENTION_DAYS`).
    pub retention_days: u32,
    /// Where the server keeps its files (`LUMEN_DATA_DIR`; the Docker image
    /// sets `/var/lib/lumen`). Only the image cache lives there so far; the
    /// rest is in the database.
    pub data_dir: Option<PathBuf>,
    /// Largest size of the image proxy's disk cache in MB; 0 turns it off
    /// (`IMAGE_CACHE_MB`; default 1024).
    pub image_cache_mb: u32,
    /// Where the image cache lives (`IMAGE_CACHE_DIR`; default: `image-cache`
    /// in the data directory, else a `lumen-image-cache` folder in the
    /// system's temporary directory).
    pub image_cache_dir: Option<PathBuf>,
    /// The Web Push (VAPID) private key, base64url (`VAPID_PRIVATE_KEY`).
    /// Unset: the server makes a key pair on first start and keeps it in
    /// the database. Set: this key is used and never stored.
    pub vapid_private_key: Option<String>,
    /// How push services can reach the operator: `mailto:` or `https:`
    /// (`VAPID_SUBJECT`; default: the public URL when it is https, else
    /// `mailto:lumen@localhost`).
    pub vapid_subject: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            database_url: String::new(),
            database_max_connections: 16,
            listen: SocketAddr::from(([0, 0, 0, 0], 8080)),
            public_url: None,
            trust_proxy: false,
            trusted_proxies: Vec::new(),
            web_dir: None,
            private_networks: PrivateNetworks::Auto,
            allowed_private_hosts: Vec::new(),
            rsshub_url: None,
            rsshub_key: None,
            rsshub_fallbacks: Vec::new(),
            fetch_timeout_secs: 30,
            fetch_user_agent: None,
            fetch_proxy: None,
            fetch_workers: 16,
            fetch_per_host: 2,
            refresh_min_secs: 600,
            refresh_default_secs: 1800,
            refresh_max_secs: 86_400,
            retention_days: 0,
            data_dir: None,
            image_cache_mb: DEFAULT_IMAGE_CACHE_MB,
            image_cache_dir: None,
            vapid_private_key: None,
            vapid_subject: None,
        }
    }
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let secret = |v: &Option<String>| v.as_ref().map(|_| "<redacted>");
        f.debug_struct("Config")
            .field("database_url", &redact_password(&self.database_url))
            .field("database_max_connections", &self.database_max_connections)
            .field("listen", &self.listen)
            .field("public_url", &self.public_url)
            .field("trust_proxy", &self.trust_proxy)
            .field("trusted_proxies", &self.trusted_proxies)
            .field("web_dir", &self.web_dir)
            .field("private_networks", &self.private_networks)
            .field("allowed_private_hosts", &self.allowed_private_hosts)
            .field("rsshub_url", &self.rsshub_url)
            .field("rsshub_key", &secret(&self.rsshub_key))
            .field("rsshub_fallbacks", &self.rsshub_fallbacks)
            .field("fetch_timeout_secs", &self.fetch_timeout_secs)
            .field("fetch_user_agent", &self.fetch_user_agent)
            .field(
                "fetch_proxy",
                &self.fetch_proxy.as_deref().map(redact_password),
            )
            .field("fetch_workers", &self.fetch_workers)
            .field("fetch_per_host", &self.fetch_per_host)
            .field("refresh_min_secs", &self.refresh_min_secs)
            .field("refresh_default_secs", &self.refresh_default_secs)
            .field("refresh_max_secs", &self.refresh_max_secs)
            .field("retention_days", &self.retention_days)
            .field("data_dir", &self.data_dir)
            .field("image_cache_mb", &self.image_cache_mb)
            .field("image_cache_dir", &self.image_cache_dir)
            .field("vapid_private_key", &secret(&self.vapid_private_key))
            .field("vapid_subject", &self.vapid_subject)
            .finish()
    }
}

/// A URL with its password replaced (`postgres://lumen:…@db/lumen`); text
/// that isn't a URL is hidden whole.
fn redact_password(u: &str) -> String {
    match url::Url::parse(u) {
        Ok(mut parsed) if parsed.password().is_some() => {
            let _ = parsed.set_password(Some("redacted"));
            parsed.to_string()
        }
        Ok(_) => u.to_owned(),
        Err(_) => "<redacted>".to_owned(),
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("reading {path}: {source}")]
    Read {
        path: String,
        source: std::io::Error,
    },
    #[error("{path}: {source}")]
    Toml {
        path: String,
        source: toml::de::Error,
    },
    #[error("{name}: {message}")]
    Env { name: &'static str, message: String },
    #[error("DATABASE_URL is required (postgres://user:password@host:5432/lumen)")]
    MissingDatabase,
    #[error("{0}")]
    Invalid(String),
}

impl Config {
    /// Loads the configuration from `LUMEN_CONFIG` (if set) and the process
    /// environment.
    pub fn load() -> Result<Self, ConfigError> {
        Self::from_sources(std::env::var("LUMEN_CONFIG").ok().as_deref(), |name| {
            std::env::var(name).ok()
        })
    }

    /// Loads from an optional TOML file and an environment lookup (tests pass
    /// their own).
    pub fn from_sources(
        file: Option<&str>,
        env: impl Fn(&str) -> Option<String>,
    ) -> Result<Self, ConfigError> {
        let mut config = match file.filter(|p| !p.trim().is_empty()) {
            Some(path) => {
                let text = std::fs::read_to_string(path).map_err(|source| ConfigError::Read {
                    path: path.to_owned(),
                    source,
                })?;
                toml::from_str(&text).map_err(|source| ConfigError::Toml {
                    path: path.to_owned(),
                    source,
                })?
            }
            None => Config::default(),
        };
        config.apply_env(&env)?;
        config.validate()?;
        Ok(config)
    }

    fn apply_env(&mut self, env: &impl Fn(&str) -> Option<String>) -> Result<(), ConfigError> {
        let get = |name: &str| {
            env(name)
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
        };
        fn parse<T: std::str::FromStr>(name: &'static str, v: &str) -> Result<T, ConfigError>
        where
            T::Err: std::fmt::Display,
        {
            v.parse().map_err(|e: T::Err| ConfigError::Env {
                name,
                message: e.to_string(),
            })
        }
        fn flag(name: &'static str, v: &str) -> Result<bool, ConfigError> {
            match v.to_ascii_lowercase().as_str() {
                "1" | "true" | "yes" | "on" => Ok(true),
                "0" | "false" | "no" | "off" => Ok(false),
                _ => Err(ConfigError::Env {
                    name,
                    message: "use true or false".into(),
                }),
            }
        }
        if let Some(v) = get("DATABASE_URL") {
            self.database_url = v;
        }
        if let Some(v) = get("DATABASE_MAX_CONNECTIONS") {
            self.database_max_connections = parse("DATABASE_MAX_CONNECTIONS", &v)?;
        }
        if let Some(v) = get("LUMEN_LISTEN") {
            self.listen = parse("LUMEN_LISTEN", &v)?;
        }
        if let Some(v) = get("LUMEN_PUBLIC_URL") {
            self.public_url = Some(parse("LUMEN_PUBLIC_URL", &v)?);
        }
        if let Some(v) = get("LUMEN_TRUST_PROXY") {
            self.trust_proxy = flag("LUMEN_TRUST_PROXY", &v)?;
        }
        if let Some(v) = get("LUMEN_WEB_DIR") {
            self.web_dir = Some(PathBuf::from(v));
        }
        if let Some(v) = get("LUMEN_TRUSTED_PROXIES") {
            self.trusted_proxies = v
                .split(',')
                .map(|h| h.trim().to_owned())
                .filter(|h| !h.is_empty())
                .collect();
        }
        if let Some(v) = get("BLOCK_PRIVATE_NETWORKS") {
            self.private_networks =
                PrivateNetworks::from_setting(&v).map_err(|message| ConfigError::Env {
                    name: "BLOCK_PRIVATE_NETWORKS",
                    message,
                })?;
        }
        if let Some(v) = get("ALLOWED_PRIVATE_HOSTS") {
            self.allowed_private_hosts = v
                .split(',')
                .map(|h| h.trim().to_owned())
                .filter(|h| !h.is_empty())
                .collect();
        }
        if let Some(v) = get("RSSHUB_URL") {
            self.rsshub_url = Some(v);
        }
        if let Some(v) = get("RSSHUB_KEY") {
            self.rsshub_key = Some(v);
        }
        if let Some(v) = get("RSSHUB_FALLBACKS") {
            self.rsshub_fallbacks = v
                .split(',')
                .map(|u| u.trim().to_owned())
                .filter(|u| !u.is_empty())
                .collect();
        }
        if let Some(v) = get("FETCH_TIMEOUT_SECS") {
            self.fetch_timeout_secs = parse("FETCH_TIMEOUT_SECS", &v)?;
        }
        if let Some(v) = get("FETCH_USER_AGENT") {
            self.fetch_user_agent = Some(v);
        }
        if let Some(v) = get("FETCH_PROXY") {
            self.fetch_proxy = Some(v);
        }
        if let Some(v) = get("FETCH_WORKERS") {
            self.fetch_workers = parse("FETCH_WORKERS", &v)?;
        }
        if let Some(v) = get("FETCH_PER_HOST") {
            self.fetch_per_host = parse("FETCH_PER_HOST", &v)?;
        }
        if let Some(v) = get("REFRESH_MIN_SECS") {
            self.refresh_min_secs = parse("REFRESH_MIN_SECS", &v)?;
        }
        if let Some(v) = get("REFRESH_DEFAULT_SECS") {
            self.refresh_default_secs = parse("REFRESH_DEFAULT_SECS", &v)?;
        }
        if let Some(v) = get("REFRESH_MAX_SECS") {
            self.refresh_max_secs = parse("REFRESH_MAX_SECS", &v)?;
        }
        if let Some(v) = get("RETENTION_DAYS") {
            self.retention_days = parse("RETENTION_DAYS", &v)?;
        }
        if let Some(v) = get("LUMEN_DATA_DIR") {
            self.data_dir = Some(PathBuf::from(v));
        }
        if let Some(v) = get("IMAGE_CACHE_MB") {
            self.image_cache_mb = parse("IMAGE_CACHE_MB", &v)?;
        }
        if let Some(v) = get("IMAGE_CACHE_DIR") {
            self.image_cache_dir = Some(PathBuf::from(v));
        }
        if let Some(v) = get("VAPID_PRIVATE_KEY") {
            self.vapid_private_key = Some(v);
        }
        if let Some(v) = get("VAPID_SUBJECT") {
            self.vapid_subject = Some(v);
        }
        Ok(())
    }

    /// The parsed `trusted_proxies` (loopback and private networks when
    /// none are set).
    pub fn trusted_proxies(&self) -> Result<lumen_api::proxy::TrustedProxies, ConfigError> {
        if self.trusted_proxies.is_empty() {
            return Ok(lumen_api::proxy::TrustedProxies::default());
        }
        lumen_api::proxy::TrustedProxies::parse(&self.trusted_proxies.join(","))
            .map_err(|e| ConfigError::Invalid(format!("LUMEN_TRUSTED_PROXIES: {e}")))
    }

    fn validate(&self) -> Result<(), ConfigError> {
        if self.database_url.is_empty() {
            return Err(ConfigError::MissingDatabase);
        }
        self.trusted_proxies()?;
        if self.database_max_connections == 0 {
            // A pool of none would make startup wait out the acquire
            // timeout and fail with "pool timed out".
            return Err(ConfigError::Invalid(
                "DATABASE_MAX_CONNECTIONS must be at least 1".into(),
            ));
        }
        if self.fetch_workers == 0 || self.fetch_per_host == 0 {
            return Err(ConfigError::Invalid(
                "FETCH_WORKERS and FETCH_PER_HOST must be at least 1".into(),
            ));
        }
        // The bounds Settings › Server accepts: a longer one would make
        // dormant feeds' next check overflow the calendar (a panic in the
        // refresh) long before it made sense.
        if !(60 <= self.refresh_min_secs
            && self.refresh_min_secs <= self.refresh_default_secs
            && self.refresh_default_secs <= self.refresh_max_secs
            && self.refresh_max_secs <= MAX_INTERVAL_SECS)
        {
            return Err(ConfigError::Invalid(
                "refresh intervals need 60 <= REFRESH_MIN_SECS <= REFRESH_DEFAULT_SECS <= REFRESH_MAX_SECS <= 604800 (7 days)"
                    .into(),
            ));
        }
        // As in Settings › Server; far more would make the cutoff date
        // overflow and stop the upkeep loop.
        if self.retention_days > MAX_RETENTION_DAYS {
            return Err(ConfigError::Invalid(format!(
                "RETENTION_DAYS must be at most {MAX_RETENTION_DAYS} (0 keeps everything)"
            )));
        }
        if let Some(u) = &self.rsshub_url {
            // No credentials, query or fragment in the address: it is shown
            // in OPML exports (the key has its own setting).
            lumen_core::rsshub::validate_instance(u)
                .map_err(|e| ConfigError::Invalid(format!("RSSHUB_URL: {e}")))?;
        }
        if !self.rsshub_fallbacks.is_empty() && self.rsshub_url.is_none() {
            return Err(ConfigError::Invalid(
                "RSSHUB_FALLBACKS needs RSSHUB_URL".into(),
            ));
        }
        for u in &self.rsshub_fallbacks {
            lumen_core::rsshub::validate_instance(u)
                .map_err(|e| ConfigError::Invalid(format!("RSSHUB_FALLBACKS: {e}")))?;
        }

        if let Some(k) = &self.vapid_private_key
            && lumen_core::webpush::Vapid::from_private(k).is_none()
        {
            return Err(ConfigError::Invalid(
                "VAPID_PRIVATE_KEY must be a base64url P-256 private key (32 bytes)".into(),
            ));
        }
        if let Some(sub) = &self.vapid_subject
            && !(sub.starts_with("mailto:") || sub.starts_with("https://"))
        {
            return Err(ConfigError::Invalid(
                "VAPID_SUBJECT must start with mailto: or https://".into(),
            ));
        }
        Ok(())
    }

    /// How Web Push is set up.
    pub fn push(&self) -> lumen_api::push::PushConfig {
        let subject = self
            .vapid_subject
            .clone()
            .unwrap_or_else(|| match &self.public_url {
                Some(u) if u.scheme() == "https" => u.origin().ascii_serialization(),
                _ => "mailto:lumen@localhost".into(),
            });
        lumen_api::push::PushConfig {
            private_key: self.vapid_private_key.clone(),
            subject,
            policy: lumen_core::webpush::EndpointPolicy::Public,
        }
    }

    pub fn fetch_settings(&self) -> FetchSettings {
        FetchSettings {
            request_timeout_secs: self.fetch_timeout_secs,
            user_agent: self.fetch_user_agent.clone(),
            proxy: self.fetch_proxy.clone(),
        }
    }

    pub fn rsshub(&self) -> Option<RsshubSettings> {
        self.rsshub_url.as_ref().map(|url| RsshubSettings {
            url: url.trim_end_matches('/').to_owned(),
            key: self.rsshub_key.clone(),
            fallbacks: self
                .rsshub_fallbacks
                .iter()
                .map(|u| RsshubInstance {
                    url: u.trim_end_matches('/').to_owned(),
                    key: None,
                })
                .collect(),
        })
    }

    /// The environment's values for the settings an admin can change
    /// (`lumen_api::fetch_settings`).
    pub fn server_defaults(&self) -> ServerDefaults {
        ServerDefaults {
            refresh: RefreshIntervals {
                min_secs: self.refresh_min_secs,
                default_secs: self.refresh_default_secs,
                max_secs: self.refresh_max_secs,
            },
            outbound: Outbound {
                user_agent: self.fetch_user_agent.clone(),
                timeout_secs: self.fetch_timeout_secs,
            },
            proxy: self.fetch_proxy.clone(),
            retention: Retention {
                days: self.retention_days,
            },
            image_cache: ImageCacheSize {
                max_mb: self.image_cache_mb,
            },
            fetch_workers: self.fetch_workers,
            fetch_per_host: self.fetch_per_host,
        }
    }

    /// Where the image cache lives.
    pub fn image_cache_dir(&self) -> PathBuf {
        match (&self.image_cache_dir, &self.data_dir) {
            (Some(dir), _) => dir.clone(),
            (None, Some(data)) => data.join("image-cache"),
            (None, None) => std::env::temp_dir().join("lumen-image-cache"),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        move |k| map.get(k).cloned()
    }

    #[test]
    fn database_url_is_required() {
        assert!(matches!(
            Config::from_sources(None, env(&[])),
            Err(ConfigError::MissingDatabase)
        ));
    }

    #[test]
    fn env_overrides_defaults() {
        let c = Config::from_sources(
            None,
            env(&[
                ("DATABASE_URL", "postgres://x"),
                ("LUMEN_LISTEN", "127.0.0.1:9000"),
                ("LUMEN_TRUST_PROXY", "yes"),
                ("BLOCK_PRIVATE_NETWORKS", "true"),
                ("ALLOWED_PRIVATE_HOSTS", "nas.lan, ,feeds.lan"),
                ("RSSHUB_URL", "http://rsshub:1200/"),
                ("RSSHUB_FALLBACKS", "https://two.test/, ,https://three.test"),
                ("RETENTION_DAYS", "90"),
                ("IMAGE_CACHE_MB", "256"),
            ]),
        )
        .unwrap();
        let hub = c.rsshub().unwrap();
        assert_eq!(
            hub.instance_urls().collect::<Vec<_>>(),
            [
                "http://rsshub:1200",
                "https://two.test",
                "https://three.test"
            ]
        );
        let d = c.server_defaults();
        assert_eq!(d.retention.days, 90);
        assert_eq!(d.image_cache.max_mb, 256);
        assert_eq!(d.refresh.default_secs, 1800);
        assert_eq!(c.listen.port(), 9000);
        assert!(c.trust_proxy);
        assert_eq!(c.private_networks, PrivateNetworks::Block);
        assert_eq!(c.allowed_private_hosts, ["nas.lan", "feeds.lan"]);
        assert_eq!(c.rsshub().unwrap().url, "http://rsshub:1200");
    }

    #[test]
    fn the_image_cache_is_on_and_in_the_data_dir() {
        let c = Config::from_sources(None, env(&[("DATABASE_URL", "postgres://x")])).unwrap();
        assert_eq!(
            c.server_defaults().image_cache.max_mb,
            DEFAULT_IMAGE_CACHE_MB
        );
        assert_eq!(
            c.image_cache_dir(),
            std::env::temp_dir().join("lumen-image-cache")
        );
        let c = Config::from_sources(
            None,
            env(&[
                ("DATABASE_URL", "postgres://x"),
                ("LUMEN_DATA_DIR", "/var/lib/lumen"),
            ]),
        )
        .unwrap();
        assert_eq!(
            c.image_cache_dir(),
            PathBuf::from("/var/lib/lumen/image-cache")
        );
        let c = Config::from_sources(
            None,
            env(&[
                ("DATABASE_URL", "postgres://x"),
                ("LUMEN_DATA_DIR", "/var/lib/lumen"),
                ("IMAGE_CACHE_DIR", "/cache"),
                ("IMAGE_CACHE_MB", "0"),
            ]),
        )
        .unwrap();
        assert_eq!(c.image_cache_dir(), PathBuf::from("/cache"));
        assert_eq!(c.server_defaults().image_cache.max_mb, 0, "0 turns it off");
    }

    #[test]
    fn trusted_proxies_and_private_networks_are_checked() {
        let base = || vec![("DATABASE_URL", "postgres://x")];
        let load = |extra: &[(&'static str, &'static str)]| {
            let mut vars = base();
            vars.extend_from_slice(extra);
            Config::from_sources(None, env(&vars))
        };
        let c = load(&[]).unwrap();
        assert!(
            c.trusted_proxies()
                .unwrap()
                .contains("172.17.0.1".parse().unwrap())
        );
        let c = load(&[("LUMEN_TRUSTED_PROXIES", "203.0.113.7, 2001:db8::/32")]).unwrap();
        let t = c.trusted_proxies().unwrap();
        assert!(t.contains("203.0.113.7".parse().unwrap()));
        assert!(!t.contains("172.17.0.1".parse().unwrap()));
        assert!(matches!(
            load(&[("LUMEN_TRUSTED_PROXIES", "10.0.0.0/40")]),
            Err(ConfigError::Invalid(_))
        ));
        // A typo stops startup instead of leaving private networks open.
        assert!(matches!(
            load(&[("BLOCK_PRIVATE_NETWORKS", "ture")]),
            Err(ConfigError::Env { .. })
        ));
        let c = load(&[("BLOCK_PRIVATE_NETWORKS", "on")]).unwrap();
        assert_eq!(c.private_networks, PrivateNetworks::Block);
    }

    #[test]
    fn file_then_env() {
        let dir = std::env::temp_dir().join(format!("lumen-config-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("lumen.toml");
        std::fs::write(
            &path,
            "database_url = \"postgres://file\"\nfetch_workers = 4\nprivate_networks = \"allow\"\n",
        )
        .unwrap();
        let c = Config::from_sources(path.to_str(), env(&[("DATABASE_URL", "postgres://env")]))
            .unwrap();
        assert_eq!(c.database_url, "postgres://env");
        assert_eq!(c.fetch_workers, 4);
        assert_eq!(c.private_networks, PrivateNetworks::Allow);

        std::fs::write(&path, "nonsense_key = 1\n").unwrap();
        assert!(matches!(
            Config::from_sources(path.to_str(), env(&[])),
            Err(ConfigError::Toml { .. })
        ));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn bad_values_are_explained() {
        let err = Config::from_sources(
            None,
            env(&[("DATABASE_URL", "postgres://x"), ("FETCH_WORKERS", "many")]),
        )
        .unwrap_err();
        assert!(err.to_string().starts_with("FETCH_WORKERS"));
        let err = Config::from_sources(
            None,
            env(&[("DATABASE_URL", "postgres://x"), ("REFRESH_MIN_SECS", "5")]),
        )
        .unwrap_err();
        assert!(matches!(err, ConfigError::Invalid(_)));
        for bad in [
            ("RSSHUB_FALLBACKS", "https://x.test"),
            ("RETENTION_DAYS", "-1"),
            ("VAPID_PRIVATE_KEY", "not-a-key"),
            ("VAPID_SUBJECT", "admin@example.com"),
            ("DATABASE_MAX_CONNECTIONS", "0"),
            // What Settings › Server refuses too.
            ("RETENTION_DAYS", "36501"),
            ("RETENTION_DAYS", "4000000000"),
            ("REFRESH_MAX_SECS", "604801"),
            ("REFRESH_MAX_SECS", "9223372036854775807"),
        ] {
            assert!(
                Config::from_sources(None, env(&[("DATABASE_URL", "postgres://x"), bad])).is_err(),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn the_longest_accepted_values_load() {
        let c = Config::from_sources(
            None,
            env(&[
                ("DATABASE_URL", "postgres://x"),
                ("RETENTION_DAYS", "36500"),
                ("REFRESH_MAX_SECS", "604800"),
            ]),
        )
        .unwrap();
        assert_eq!(c.server_defaults().retention.days, 36_500);
        assert_eq!(c.server_defaults().refresh.max_secs, 604_800);
    }

    #[test]
    fn debug_output_leaves_secrets_out() {
        let config = Config::from_sources(
            None,
            env(&[
                ("DATABASE_URL", "postgres://lumen:hunter2@db:5432/lumen"),
                ("RSSHUB_URL", "http://rsshub:1200"),
                ("RSSHUB_KEY", "hub-secret"),
                ("FETCH_PROXY", "http://user:proxy-secret@proxy:3128"),
                (
                    "VAPID_PRIVATE_KEY",
                    "q1dXpw3UpT5VOmu_cf_v6ih07Aems3njxI-JWgLcM94",
                ),
            ]),
        )
        .unwrap();
        let shown = format!("{config:?}");
        for secret in ["hunter2", "hub-secret", "proxy-secret", "q1dXpw3UpT5V"] {
            assert!(!shown.contains(secret), "{shown}");
        }
        assert!(
            shown.contains("postgres://lumen:redacted@db:5432/lumen"),
            "{shown}"
        );
        assert!(shown.contains("http://rsshub:1200"), "{shown}");
    }

    #[test]
    fn web_push_settings() {
        let c = Config::from_sources(None, env(&[("DATABASE_URL", "postgres://x")])).unwrap();
        assert_eq!(c.push().subject, "mailto:lumen@localhost");
        assert!(c.push().private_key.is_none());
        let key = lumen_core::webpush::Vapid::generate().private_b64();
        let c = Config::from_sources(
            None,
            env(&[
                ("DATABASE_URL", "postgres://x"),
                ("LUMEN_PUBLIC_URL", "https://reader.example.com/app"),
                ("VAPID_PRIVATE_KEY", &key),
            ]),
        )
        .unwrap();
        assert_eq!(c.push().subject, "https://reader.example.com");
        assert_eq!(c.push().private_key.as_deref(), Some(key.as_str()));
        let c = Config::from_sources(
            None,
            env(&[
                ("DATABASE_URL", "postgres://x"),
                ("VAPID_SUBJECT", "mailto:ops@example.com"),
            ]),
        )
        .unwrap();
        assert_eq!(c.push().subject, "mailto:ops@example.com");
    }
}
