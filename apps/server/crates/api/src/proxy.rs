//! Which peers may speak for the client in `X-Forwarded-*` headers.
//!
//! With `LUMEN_TRUST_PROXY` on, the client's address (rate limits), the
//! scheme (`Secure` cookies) and the host (the CSRF check) come from the
//! reverse proxy's headers. Only a connection from the proxy itself may set
//! them: a client that reaches the server directly (a port published beyond
//! loopback) has its forwarded headers removed before anything reads them.

use std::net::IpAddr;

use axum::{
    extract::{Request, State},
    middleware::Next,
    response::Response,
};

use crate::{AppState, auth::connect_addr};

/// Address ranges, as `address/prefix` (or a bare address).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustedProxies(Vec<(IpAddr, u8)>);

impl TrustedProxies {
    /// Where a reverse proxy usually is: this machine, or a private network
    /// (a container network, the LAN).
    pub const DEFAULT: &'static str =
        "127.0.0.0/8, ::1/128, 10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16, fc00::/7";

    /// Parses a comma-separated list of ranges.
    pub fn parse(list: &str) -> Result<Self, String> {
        let mut ranges = Vec::new();
        for item in list.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            let (addr, prefix) = match item.split_once('/') {
                Some((a, p)) => (a, Some(p)),
                None => (item, None),
            };
            let addr: IpAddr = addr
                .parse()
                .map_err(|_| format!("{item:?} isn't an address or address/prefix"))?;
            let max = if addr.is_ipv4() { 32 } else { 128 };
            let prefix = match prefix {
                Some(p) => p
                    .parse::<u8>()
                    .ok()
                    .filter(|p| *p <= max)
                    .ok_or_else(|| format!("{item:?} has a bad prefix length"))?,
                None => max,
            };
            ranges.push((addr, prefix));
        }
        if ranges.is_empty() {
            return Err("no address ranges given".into());
        }
        Ok(Self(ranges))
    }

    pub fn contains(&self, ip: IpAddr) -> bool {
        // An IPv4 client on a dual-stack socket shows as ::ffff:a.b.c.d.
        let ip = match ip {
            IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, IpAddr::V4),
            v4 => v4,
        };
        self.0.iter().any(|(net, prefix)| match (net, ip) {
            (IpAddr::V4(n), IpAddr::V4(a)) => {
                let mask = u32::MAX.checked_shl(32 - u32::from(*prefix)).unwrap_or(0);
                u32::from(*n) & mask == u32::from(a) & mask
            }
            (IpAddr::V6(n), IpAddr::V6(a)) => {
                let mask = u128::MAX.checked_shl(128 - u32::from(*prefix)).unwrap_or(0);
                u128::from(*n) & mask == u128::from(a) & mask
            }
            _ => false,
        })
    }
}

impl Default for TrustedProxies {
    fn default() -> Self {
        Self::parse(Self::DEFAULT).expect("the default list parses")
    }
}

const FORWARDED: [&str; 4] = [
    "x-forwarded-for",
    "x-forwarded-proto",
    "x-forwarded-host",
    "forwarded",
];

/// Removes the forwarded headers of a request that didn't come from a
/// trusted proxy. (Without the connecting address, which only happens when
/// the router is driven directly, as in tests, the headers stay.)
pub async fn forwarded_headers(
    State(s): State<AppState>,
    mut req: Request,
    next: Next,
) -> Response {
    if s.config.trust_proxy
        && let Some(peer) = connect_addr(req.extensions())
        && !s.config.trusted_proxies.contains(peer.ip())
    {
        let headers = req.headers_mut();
        for name in FORWARDED {
            headers.remove(name);
        }
    }
    next.run(req).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn ranges() {
        let t = TrustedProxies::default();
        for yes in [
            "127.0.0.1",
            "10.1.2.3",
            "172.17.0.1",
            "172.31.255.255",
            "192.168.1.34",
            "::1",
            "fd00::5",
            "::ffff:172.18.0.2",
        ] {
            assert!(t.contains(ip(yes)), "{yes}");
        }
        for no in [
            "8.8.8.8",
            "172.32.0.1",
            "192.169.0.1",
            "2001:db8::1",
            "::ffff:1.2.3.4",
        ] {
            assert!(!t.contains(ip(no)), "{no}");
        }
        let one = TrustedProxies::parse("203.0.113.7, 2001:db8::/32").unwrap();
        assert!(one.contains(ip("203.0.113.7")));
        assert!(!one.contains(ip("203.0.113.8")));
        assert!(one.contains(ip("2001:db8:1::9")));
        let all = TrustedProxies::parse("0.0.0.0/0").unwrap();
        assert!(all.contains(ip("8.8.8.8")));
        for bad in ["", "nope", "10.0.0.0/33", "::/129", "1.2.3.4/x"] {
            assert!(TrustedProxies::parse(bad).is_err(), "{bad}");
        }
    }
}
