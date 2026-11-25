//! Where the server may connect (protection against server-side request
//! forgery). Every outbound client resolves names through [`GuardedResolver`]
//! and checks redirect targets, so a feed, image, webhook or integration URL
//! can't reach addresses it shouldn't, by name, by IP literal or by redirect.
//!
//! Always refused: link-local addresses (including cloud metadata services
//! such as 169.254.169.254), unspecified, broadcast and multicast addresses.
//! With `BLOCK_PRIVATE_NETWORKS=true`, loopback and private ranges are
//! refused too; leave it off when Lumen should reach services on its own
//! network (an RSSHub sidecar, Ollama, a LAN feed).

use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs},
    sync::{Arc, OnceLock},
};

use reqwest::dns::{Addrs, Name, Resolve, Resolving};

/// `BLOCK_PRIVATE_NETWORKS` (read once).
pub fn block_private() -> bool {
    static B: OnceLock<bool> = OnceLock::new();
    *B.get_or_init(|| {
        std::env::var("BLOCK_PRIVATE_NETWORKS")
            .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
            .unwrap_or(false)
    })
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
    let always_blocked = v.is_unicast_link_local()
        || v.is_unspecified()
        || v.is_multicast()
        // AWS's IPv6 metadata service.
        || v == Ipv6Addr::new(0xfd00, 0xec2, 0, 0, 0, 0, 0, 0x254);
    let private = v.is_loopback() || v.is_unique_local();
    !(always_blocked || block_private && private)
}

/// May the server connect to `ip`?
pub fn allowed(ip: IpAddr) -> bool {
    allowed_with(ip, block_private())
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
    if allowed(ip) {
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
            let ok: Vec<SocketAddr> = addrs.into_iter().filter(|a| allowed(a.ip())).collect();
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
    let ok: Vec<SocketAddr> = addrs.into_iter().filter(|a| allowed(a.ip())).collect();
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
        assert!(check_url(&url::Url::parse("http://169.254.169.254/latest").unwrap()).is_err());
        assert!(check_url(&url::Url::parse("https://example.com/").unwrap()).is_ok());
    }
}
