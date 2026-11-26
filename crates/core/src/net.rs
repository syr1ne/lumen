//! Where the server may connect (protection against server-side request
//! forgery). Every outbound client resolves names through [`GuardedResolver`]
//! and checks redirect targets, so a feed, image, webhook or integration URL
//! can't reach addresses it shouldn't, by name, by IP literal or by redirect.
//!
//! Always refused: link-local addresses (including cloud metadata services
//! such as 169.254.169.254), unspecified, broadcast and multicast addresses.
//!
//! Loopback and private ranges: refused once the server has more than one
//! account (any user could otherwise probe the server's own network), unless
//! `BLOCK_PRIVATE_NETWORKS` says otherwise (`true`: always refused, `false`:
//! never). Hosts in `ALLOWED_PRIVATE_HOSTS` (comma-separated) and the RSSHub
//! instances an admin configured stay reachable either way.

use std::{
    collections::HashSet,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs},
    sync::{
        Arc, OnceLock, RwLock,
        atomic::{AtomicBool, AtomicU8, Ordering},
    },
};

use reqwest::dns::{Addrs, Name, Resolve, Resolving};

static MULTI_USER: AtomicBool = AtomicBool::new(false);

/// 0: automatic, 1: always block, 2: never block. Starts from
/// `BLOCK_PRIVATE_NETWORKS`.
fn mode() -> &'static AtomicU8 {
    static M: OnceLock<AtomicU8> = OnceLock::new();
    M.get_or_init(|| {
        let v = std::env::var("BLOCK_PRIVATE_NETWORKS").unwrap_or_default();
        AtomicU8::new(match v.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" => 1,
            "0" | "false" | "no" => 2,
            _ => 0,
        })
    })
}

fn configured() -> Option<bool> {
    match mode().load(Ordering::Relaxed) {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    }
}

/// Override `BLOCK_PRIVATE_NETWORKS` (`None`: automatic). Test suites that
/// fetch from local mock servers use `Some(false)`.
pub fn set_block_private(block: Option<bool>) {
    mode().store(
        match block {
            Some(true) => 1,
            Some(false) => 2,
            None => 0,
        },
        Ordering::Relaxed,
    );
}

/// Tell the guard whether more than one account exists.
pub fn set_multi_user(multi: bool) {
    MULTI_USER.store(multi, Ordering::Relaxed);
}

/// Are loopback and private ranges refused right now?
pub fn block_private() -> bool {
    configured().unwrap_or_else(|| MULTI_USER.load(Ordering::Relaxed))
}

fn allowed_hosts() -> &'static RwLock<HashSet<String>> {
    static H: OnceLock<RwLock<HashSet<String>>> = OnceLock::new();
    H.get_or_init(|| RwLock::new(HashSet::new()))
}

/// Hosts that may resolve to private addresses: `ALLOWED_PRIVATE_HOSTS` plus
/// `extra` (the RSSHub instances from the admin's fetch settings).
pub fn set_allowed_hosts<'a>(extra: impl IntoIterator<Item = &'a str>) {
    let mut set: HashSet<String> = std::env::var("ALLOWED_PRIVATE_HOSTS")
        .unwrap_or_default()
        .split(',')
        .map(|h| h.trim().to_ascii_lowercase())
        .filter(|h| !h.is_empty())
        .collect();
    set.extend(
        extra
            .into_iter()
            .filter_map(|u| url::Url::parse(u).ok())
            .filter_map(|u| {
                u.host_str()
                    .map(|h| h.trim_matches(['[', ']']).to_ascii_lowercase())
            }),
    );
    *allowed_hosts().write().unwrap() = set;
}

fn host_allowed(host: &str) -> bool {
    let h = host.trim_matches(['[', ']']).to_ascii_lowercase();
    allowed_hosts().read().unwrap().contains(&h)
}

/// May the server connect to `ip` for `host`?
fn allowed_for(host: &str, ip: IpAddr) -> bool {
    allowed_with(ip, block_private() && !host_allowed(host))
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

/// Refuse URLs whose host is an IP address the server may not reach (names
/// are checked when they're resolved).
pub fn check_url(u: &url::Url) -> Result<(), String> {
    let ip = match u.host() {
        Some(url::Host::Ipv4(v)) => IpAddr::V4(v),
        Some(url::Host::Ipv6(v)) => IpAddr::V6(v),
        _ => return Ok(()),
    };
    if allowed_for(u.host_str().unwrap_or(""), ip) {
        Ok(())
    } else {
        Err(format!("Lumen doesn't connect to {ip}"))
    }
}

/// Follow up to `max` redirects, never to a refused address.
pub fn redirect_policy(max: usize) -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(move |attempt| {
        if attempt.previous().len() >= max {
            return attempt.error("too many redirects");
        }
        match check_url(attempt.url()) {
            Ok(()) => attempt.follow(),
            Err(e) => attempt.error(e),
        }
    })
}

/// A DNS resolver that drops refused addresses.
#[derive(Debug, Default)]
pub struct GuardedResolver;

impl Resolve for GuardedResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_string();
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
                .filter(|a| allowed_for(&host, a.ip()))
                .collect();
            if ok.is_empty() {
                return Err(format!("Lumen doesn't connect to {host} (a refused address)").into());
            }
            Ok(Box::new(ok.into_iter()) as Addrs)
        })
    }
}

/// Resolve `host:port` for a non-HTTP connection (IMAP, SMTP), keeping only
/// addresses the server may reach.
pub async fn resolve_host(host: &str, port: u16) -> Result<Vec<SocketAddr>, String> {
    let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host, port))
        .await
        .map_err(|e| format!("couldn't find {host}: {e}"))?
        .collect();
    let ok: Vec<SocketAddr> = addrs
        .into_iter()
        .filter(|a| allowed_for(host, a.ip()))
        .collect();
    if ok.is_empty() {
        return Err(format!(
            "Lumen doesn't connect to {host} (a refused address)"
        ));
    }
    Ok(ok)
}

/// The resolver, ready for `ClientBuilder::dns_resolver`.
pub fn resolver() -> Arc<GuardedResolver> {
    Arc::new(GuardedResolver)
}

/// Most bytes read from a response whose size the server doesn't control
/// (AI providers, MCP servers, integrations, notification services…).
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
        assert!(check_url(&url::Url::parse("http://169.254.169.254/latest").unwrap()).is_err());
        assert!(check_url(&url::Url::parse("https://example.com/").unwrap()).is_ok());
    }
}
