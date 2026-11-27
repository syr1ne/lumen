//! Where the server may connect (protection against server-side request
//! forgery). Every outbound client resolves names through [`GuardedResolver`]
//! and checks IP literals and redirect targets with [`Guard::check_url`], so a
//! feed, image, webhook or integration URL can't reach addresses it shouldn't,
//! by name, by IP literal or by redirect.
//!
//! Always refused: link-local addresses (including cloud metadata services
//! such as 169.254.169.254), unspecified, broadcast and multicast addresses,
//! `0.0.0.0/8`, and the same addresses embedded in IPv6 (IPv4-mapped, NAT64,
//! 6to4, IPv4-compatible).
//!
//! Loopback and private ranges: refused once the server has more than one
//! account (any user could otherwise probe the server's own network), unless
//! the operator chose otherwise with [`PrivateNetworks`]. Hosts the operator
//! allows explicitly, and the RSSHub instances an admin configured, stay
//! reachable either way.
//!
//! The policy lives in a [`Guard`] value rather than in process-wide state:
//! the server builds one from its configuration and hands clones to whatever
//! makes outbound requests.

use std::{
    collections::HashSet,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs},
    sync::{
        Arc, PoisonError, RwLock,
        atomic::{AtomicBool, Ordering},
    },
};

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use serde::{Deserialize, Serialize};

/// How loopback and private ranges (RFC 1918, carrier-grade NAT, IPv6 unique
/// local) are treated. Link-local, metadata and the other always-refused
/// addresses are refused in every mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrivateNetworks {
    /// Refused once the server has more than one account.
    #[default]
    Auto,
    /// Always refused.
    Block,
    /// Never refused (a single-person server reaching LAN feeds or a local
    /// Ollama). Only the operator can choose this.
    Allow,
}

impl PrivateNetworks {
    /// Read the `BLOCK_PRIVATE_NETWORKS` setting: `true`/`1`/`yes` blocks,
    /// `false`/`0`/`no` allows, anything else (or empty) is automatic.
    pub fn from_setting(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" => Self::Block,
            "0" | "false" | "no" => Self::Allow,
            _ => Self::Auto,
        }
    }
}

/// The outbound network policy. Cheap to clone; clones share state, so
/// [`Guard::set_multi_user`] and [`Guard::set_rsshub_instances`] apply to
/// every client built from it.
#[derive(Debug, Clone)]
pub struct Guard(Arc<GuardState>);

#[derive(Debug)]
struct GuardState {
    mode: PrivateNetworks,
    /// Starts `true`: until the server has counted its accounts, assume
    /// several (fail closed).
    multi_user: AtomicBool,
    /// From the operator (`ALLOWED_PRIVATE_HOSTS`).
    operator_hosts: HashSet<String>,
    /// The admin's RSSHub instances.
    rsshub_hosts: RwLock<HashSet<String>>,
}

impl Guard {
    /// A guard with the operator's private-network mode and the host names
    /// that may still resolve to private addresses (`ALLOWED_PRIVATE_HOSTS`,
    /// compared case-insensitively).
    ///
    /// Until [`Guard::set_multi_user`] is called the guard assumes the server
    /// has several accounts, so [`PrivateNetworks::Auto`] starts out blocking.
    pub fn new<I, S>(mode: PrivateNetworks, allowed_private_hosts: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let operator_hosts = allowed_private_hosts
            .into_iter()
            .map(|h| h.as_ref().trim().to_ascii_lowercase())
            .filter(|h| !h.is_empty())
            .collect();
        Self(Arc::new(GuardState {
            mode,
            multi_user: AtomicBool::new(true),
            operator_hosts,
            rsshub_hosts: RwLock::new(HashSet::new()),
        }))
    }

    /// Tell the guard whether more than one account exists (call at startup
    /// and whenever an account is created or deleted).
    pub fn set_multi_user(&self, multi: bool) {
        self.0.multi_user.store(multi, Ordering::Relaxed);
    }

    /// The admin's RSSHub instance URLs: their hosts stay reachable even on
    /// the private network (an RSSHub sidecar). Replaces the previous list.
    pub fn set_rsshub_instances<'a>(&self, urls: impl IntoIterator<Item = &'a str>) {
        let hosts = urls
            .into_iter()
            .filter_map(|u| url::Url::parse(u).ok())
            .filter_map(|u| {
                u.host_str()
                    .map(|h| h.trim_matches(['[', ']']).to_ascii_lowercase())
            })
            .collect();
        *self
            .0
            .rsshub_hosts
            .write()
            .unwrap_or_else(PoisonError::into_inner) = hosts;
    }

    /// Are loopback and private ranges refused right now?
    pub fn blocks_private(&self) -> bool {
        match self.0.mode {
            PrivateNetworks::Block => true,
            PrivateNetworks::Allow => false,
            PrivateNetworks::Auto => self.0.multi_user.load(Ordering::Relaxed),
        }
    }

    fn host_allowed(&self, host: &str) -> bool {
        let h = host.trim_matches(['[', ']']).to_ascii_lowercase();
        self.0.operator_hosts.contains(&h)
            || self
                .0
                .rsshub_hosts
                .read()
                .unwrap_or_else(PoisonError::into_inner)
                .contains(&h)
    }

    /// May the server connect to `ip`, reached as `host`?
    pub fn allows(&self, host: &str, ip: IpAddr) -> bool {
        allowed_with(ip, self.blocks_private() && !self.host_allowed(host))
    }

    /// Refuse URLs whose host is an IP address the server may not reach
    /// (names are checked when they're resolved, by [`GuardedResolver`]).
    pub fn check_url(&self, u: &url::Url) -> Result<(), String> {
        let ip = match u.host() {
            Some(url::Host::Ipv4(v)) => IpAddr::V4(v),
            Some(url::Host::Ipv6(v)) => IpAddr::V6(v),
            _ => return Ok(()),
        };
        if self.allows(u.host_str().unwrap_or(""), ip) {
            Ok(())
        } else {
            Err(format!("Lumen doesn't connect to {ip}"))
        }
    }

    /// Follow up to `max` redirects, never to a refused address.
    pub fn redirect_policy(&self, max: usize) -> reqwest::redirect::Policy {
        let guard = self.clone();
        reqwest::redirect::Policy::custom(move |attempt| {
            if attempt.previous().len() >= max {
                return attempt.error("too many redirects");
            }
            match guard.check_url(attempt.url()) {
                Ok(()) => attempt.follow(),
                Err(e) => attempt.error(e),
            }
        })
    }

    /// The resolver, ready for `ClientBuilder::dns_resolver`.
    pub fn resolver(&self) -> Arc<GuardedResolver> {
        Arc::new(GuardedResolver {
            guard: self.clone(),
        })
    }

    /// Resolve `host:port` for a non-HTTP connection, keeping only addresses
    /// the server may reach.
    pub async fn resolve_host(&self, host: &str, port: u16) -> Result<Vec<SocketAddr>, String> {
        let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host, port))
            .await
            .map_err(|e| format!("couldn't find {host}: {e}"))?
            .collect();
        let ok: Vec<SocketAddr> = addrs
            .into_iter()
            .filter(|a| self.allows(host, a.ip()))
            .collect();
        if ok.is_empty() {
            return Err(format!(
                "Lumen doesn't connect to {host} (a refused address)"
            ));
        }
        Ok(ok)
    }
}

fn v4_allowed(v: Ipv4Addr, block_private: bool) -> bool {
    let o = v.octets();
    let always_blocked = v.is_link_local()
        || v.is_unspecified()
        || v.is_broadcast()
        || v.is_multicast()
        || o[0] == 0
        // Alibaba Cloud's metadata service.
        || o == [100, 100, 100, 200];
    let private = v.is_loopback()
        || v.is_private()
        // Carrier-grade NAT (100.64.0.0/10), also used by Tailscale.
        || (o[0] == 100 && (o[1] & 0xc0) == 64);
    !(always_blocked || block_private && private)
}

fn v6_allowed(v: Ipv6Addr, block_private: bool) -> bool {
    if let Some(v4) = v.to_ipv4_mapped() {
        return v4_allowed(v4, block_private);
    }
    let s = v.segments();
    let v4 = |a: u16, b: u16| Ipv4Addr::new((a >> 8) as u8, a as u8, (b >> 8) as u8, b as u8);
    // Addresses that embed an IPv4 one: NAT64 (64:ff9b::/96), 6to4
    // (2002::/16) and the old IPv4-compatible form (::a.b.c.d).
    let embedded = if s[0] == 0x64 && s[1] == 0xff9b && s[2..6] == [0; 4] {
        Some(v4(s[6], s[7]))
    } else if s[0] == 0x2002 {
        Some(v4(s[1], s[2]))
    } else if s[..6] == [0; 6] && (s[6] != 0 || s[7] > 1) {
        Some(v4(s[6], s[7]))
    } else {
        None
    };
    if embedded.is_some_and(|a| !v4_allowed(a, block_private)) {
        return false;
    }
    let always_blocked = v.is_unicast_link_local()
        || v.is_unspecified()
        || v.is_multicast()
        // AWS's IPv6 metadata service.
        || v == Ipv6Addr::new(0xfd00, 0xec2, 0, 0, 0, 0, 0, 0x254);
    let private = v.is_loopback() || v.is_unique_local();
    !(always_blocked || block_private && private)
}

fn allowed_with(ip: IpAddr, block_private: bool) -> bool {
    match ip {
        IpAddr::V4(v) => v4_allowed(v, block_private),
        IpAddr::V6(v) => v6_allowed(v, block_private),
    }
}

/// A DNS resolver that drops refused addresses. Built by [`Guard::resolver`].
#[derive(Debug)]
pub struct GuardedResolver {
    guard: Guard,
}

impl Resolve for GuardedResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_string();
        let guard = self.guard.clone();
        Box::pin(async move {
            let lookup = host.clone();
            let addrs: Vec<SocketAddr> = tokio::task::spawn_blocking(move || {
                (lookup.as_str(), 0)
                    .to_socket_addrs()
                    .map(Iterator::collect)
            })
            .await??;
            let ok: Vec<SocketAddr> = addrs
                .into_iter()
                .filter(|a| guard.allows(&host, a.ip()))
                .collect();
            if ok.is_empty() {
                return Err(format!("Lumen doesn't connect to {host} (a refused address)").into());
            }
            Ok(Box::new(ok.into_iter()) as Addrs)
        })
    }
}

/// Most bytes read from a response whose size the server doesn't control
/// (AI providers, MCP servers, notification services…).
pub const BODY_LIMIT: usize = 8 * 1024 * 1024;

/// Read at most `max` bytes of a response body; anything beyond is dropped,
/// so an endless or huge answer can't exhaust memory.
pub async fn bytes_limited(mut resp: reqwest::Response, max: usize) -> reqwest::Result<Vec<u8>> {
    let mut out = Vec::new();
    while let Some(chunk) = resp.chunk().await? {
        let room = max.saturating_sub(out.len());
        out.extend_from_slice(&chunk[..chunk.len().min(room)]);
        if out.len() >= max {
            break;
        }
    }
    Ok(out)
}

/// [`bytes_limited`] as text (invalid UTF-8 replaced).
pub async fn text_limited(resp: reqwest::Response, max: usize) -> reqwest::Result<String> {
    Ok(String::from_utf8_lossy(&bytes_limited(resp, max).await?).into_owned())
}

/// [`bytes_limited`] parsed as JSON.
pub async fn json_limited<T: serde::de::DeserializeOwned>(
    resp: reqwest::Response,
    max: usize,
) -> Result<T, String> {
    let bytes = bytes_limited(resp, max).await.map_err(|e| e.to_string())?;
    serde_json::from_slice(&bytes).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(s: &str, strict: bool) -> bool {
        allowed_with(s.parse().unwrap(), strict)
    }

    fn url(s: &str) -> url::Url {
        url::Url::parse(s).unwrap()
    }

    #[test]
    fn address_policy() {
        // Always refused.
        for a in [
            "169.254.169.254",
            "0.0.0.0",
            "255.255.255.255",
            "224.0.0.1",
            "100.100.100.200",
            "fe80::1",
            "::",
            "fd00:ec2::254",
            "::ffff:169.254.169.254",
        ] {
            assert!(!ok(a, false), "{a}");
        }
        // Public addresses are fine either way.
        for a in ["93.184.216.34", "2606:2800:220:1:248:1893:25c8:1946"] {
            assert!(ok(a, false) && ok(a, true), "{a}");
        }
        // Private ranges only when not blocking them.
        for a in [
            "127.0.0.1",
            "10.1.2.3",
            "192.168.1.10",
            "172.16.0.1",
            "100.64.0.1",
            "::1",
            "fd12::1",
            "::ffff:10.0.0.1",
        ] {
            assert!(ok(a, false), "{a}");
            assert!(!ok(a, true), "{a}");
        }
        // IPv4 hidden inside IPv6.
        for a in [
            "64:ff9b::a9fe:a9fe",
            "2002:a9fe:a9fe::1",
            "::169.254.169.254",
        ] {
            assert!(!ok(a, false), "{a}");
        }
        assert!(!ok("64:ff9b::a00:1", true) && ok("64:ff9b::a00:1", false));
        let guard = Guard::new(PrivateNetworks::Auto, [""; 0]);
        assert!(
            guard
                .check_url(&url("http://169.254.169.254/latest"))
                .is_err()
        );
        assert!(guard.check_url(&url("https://example.com/")).is_ok());
    }

    #[test]
    fn modes_and_multi_user() {
        let lan = url("http://192.168.1.10/feed");
        // Automatic: blocks until told there is only one account.
        let auto = Guard::new(PrivateNetworks::Auto, [""; 0]);
        assert!(auto.blocks_private() && auto.check_url(&lan).is_err());
        auto.set_multi_user(false);
        assert!(!auto.blocks_private() && auto.check_url(&lan).is_ok());
        auto.set_multi_user(true);
        assert!(auto.check_url(&lan).is_err());

        let block = Guard::new(PrivateNetworks::Block, [""; 0]);
        block.set_multi_user(false);
        assert!(block.check_url(&lan).is_err());

        let allow = Guard::new(PrivateNetworks::Allow, [""; 0]);
        assert!(allow.check_url(&lan).is_ok());
        // Metadata stays refused even when private networks are allowed.
        assert!(allow.check_url(&url("http://169.254.169.254/")).is_err());
        assert!(allow.check_url(&url("http://[fe80::1]/")).is_err());

        assert_eq!(
            PrivateNetworks::from_setting(" TRUE "),
            PrivateNetworks::Block
        );
        assert_eq!(PrivateNetworks::from_setting("no"), PrivateNetworks::Allow);
        assert_eq!(PrivateNetworks::from_setting(""), PrivateNetworks::Auto);
    }

    #[test]
    fn allowed_hosts_never_unlock_always_refused_addresses() {
        let g = Guard::new(PrivateNetworks::Block, ["RSS.lan", "169.254.169.254"]);
        assert!(g.allows("rss.lan", "10.0.0.5".parse().unwrap()));
        assert!(!g.allows("other.lan", "10.0.0.5".parse().unwrap()));
        assert!(g.check_url(&url("http://169.254.169.254/")).is_err());

        g.set_rsshub_instances(["http://RSSHub:1200", "http://[fd00::2]:1200/"]);
        assert!(g.allows("rsshub", "172.18.0.3".parse().unwrap()));
        assert!(g.check_url(&url("http://[fd00::2]:1200/x")).is_ok());
        assert!(g.check_url(&url("http://[fd00::3]:1200/x")).is_err());
        // Replacing the list drops the old instances.
        g.set_rsshub_instances([]);
        assert!(!g.allows("rsshub", "172.18.0.3".parse().unwrap()));
    }

    #[tokio::test]
    async fn resolver_and_resolve_host_drop_refused_addresses() {
        let g = Guard::new(PrivateNetworks::Block, [""; 0]);
        assert!(g.resolve_host("localhost", 80).await.is_err());
        let name: Name = "localhost".parse().unwrap();
        assert!(g.resolver().resolve(name).await.is_err());

        let open = Guard::new(PrivateNetworks::Allow, [""; 0]);
        let addrs = open.resolve_host("localhost", 80).await.unwrap();
        assert!(addrs.iter().all(|a| a.ip().is_loopback()));
    }
}
