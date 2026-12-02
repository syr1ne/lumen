//! Where the server may connect (protection against server-side request
//! forgery). Every outbound client resolves names through [`GuardedResolver`]
//! and checks IP literals and redirect targets with [`Guard::check_url`], so a
//! feed, image, webhook or integration URL can't reach addresses it shouldn't,
//! by name, by IP literal or by redirect.
//!
//! Always refused: link-local addresses (including cloud metadata services
//! such as 169.254.169.254), unspecified, broadcast, multicast and reserved
//! (`240.0.0.0/4`) addresses, `0.0.0.0/8`, and the same addresses embedded
//! in IPv6 (IPv4-mapped and -translated, NAT64, 6to4, Teredo,
//! IPv4-compatible).
//!
//! Loopback and private ranges: refused once the server has more than one
//! account (any user could otherwise probe the server's own network), unless
//! the operator chose otherwise with [`PrivateNetworks`]. Hosts the operator
//! allows explicitly stay reachable either way, and so do the RSSHub
//! instances an admin configured, but only on each instance's own port (an
//! instance at `http://localhost:1200` mustn't open the host's other
//! services).
//!
//! The policy lives in a [`Guard`] value rather than in process-wide state:
//! the server builds one from its configuration and hands clones to whatever
//! makes outbound requests.

use std::{
    collections::{HashMap, HashSet},
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs},
    sync::{
        Arc, Mutex, PoisonError, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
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
    /// Reads the `BLOCK_PRIVATE_NETWORKS` setting: `true`/`1`/`yes`/`on`/
    /// `block` blocks, `false`/`0`/`no`/`off`/`allow` allows, `auto` or
    /// empty is automatic. Anything else is an error: a typo mustn't quietly
    /// leave private networks reachable.
    pub fn from_setting(value: &str) -> Result<Self, String> {
        match value.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" | "on" | "block" => Ok(Self::Block),
            "0" | "false" | "no" | "off" | "allow" => Ok(Self::Allow),
            "" | "auto" => Ok(Self::Auto),
            other => Err(format!(
                "{other:?}: use true (block), false (allow) or auto"
            )),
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
    /// The admin's RSSHub instances: host → the ports they listen on.
    rsshub_hosts: RwLock<HashMap<String, HashSet<u16>>>,
    /// Names [`Guard::check_kept`] looked up lately, and their addresses.
    looked_up: Mutex<HashMap<String, LookedUp>>,
    /// Lookups [`Guard::check_kept`] made (tests).
    #[cfg(test)]
    lookups: std::sync::atomic::AtomicUsize,
}

/// A name's lookup for [`Guard::check_kept`]: under way (every check that
/// needs it waits for this one), or when it ended and its addresses (none
/// if the name didn't resolve: remembered too).
type LookedUp = Arc<tokio::sync::OnceCell<(Instant, Option<Arc<[IpAddr]>>)>>;

/// How long [`Guard::check_kept`] trusts a name's addresses, or that it
/// has none.
const KEPT_LOOKUP_FOR: Duration = Duration::from_secs(60);
/// Names [`Guard::check_kept`] remembers; past that it starts over.
const KEPT_LOOKUPS: usize = 1024;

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
            rsshub_hosts: RwLock::new(HashMap::new()),
            looked_up: Mutex::default(),
            #[cfg(test)]
            lookups: std::sync::atomic::AtomicUsize::new(0),
        }))
    }

    /// Tell the guard whether more than one account exists (call at startup
    /// and whenever an account is created or deleted).
    pub fn set_multi_user(&self, multi: bool) {
        self.0.multi_user.store(multi, Ordering::Relaxed);
    }

    /// The admin's RSSHub instance URLs: their hosts stay reachable even on
    /// the private network (an RSSHub sidecar), on the instances' ports
    /// only. Replaces the previous list.
    pub fn set_rsshub_instances<'a>(&self, urls: impl IntoIterator<Item = &'a str>) {
        let mut hosts: HashMap<String, HashSet<u16>> = HashMap::new();
        for u in urls.into_iter().filter_map(|u| url::Url::parse(u).ok()) {
            if let (Some(host), Some(port)) = (u.host_str(), u.port_or_known_default()) {
                hosts
                    .entry(host.trim_matches(['[', ']']).to_ascii_lowercase())
                    .or_default()
                    .insert(port);
            }
        }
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
                .contains_key(&h)
    }

    /// `Err` when `u`'s host is reachable on the private network only as an
    /// RSSHub instance and `u` names another port. The resolver can't see
    /// ports, so this is checked on the URL, at every hop.
    fn check_rsshub_port(&self, u: &url::Url) -> Result<(), String> {
        let Some(host) = u.host_str() else {
            return Ok(());
        };
        let h = host.trim_matches(['[', ']']).to_ascii_lowercase();
        if !self.blocks_private() || self.0.operator_hosts.contains(&h) {
            return Ok(());
        }
        let hosts = self
            .0
            .rsshub_hosts
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        match (hosts.get(&h), u.port_or_known_default()) {
            (Some(ports), Some(port)) if !ports.contains(&port) => Err(format!(
                "Lumen reaches {h} only on its RSSHub instance's port"
            )),
            _ => Ok(()),
        }
    }

    /// May the server connect to `ip`, reached as `host`?
    pub fn allows(&self, host: &str, ip: IpAddr) -> bool {
        allowed_with(ip, self.blocks_private() && !self.host_allowed(host))
    }

    /// Refuse URLs whose host is an IP address the server may not reach
    /// (names are checked when they're resolved, by [`GuardedResolver`]),
    /// and other ports of hosts allowed only as RSSHub instances.
    pub fn check_url(&self, u: &url::Url) -> Result<(), String> {
        self.check_rsshub_port(u)?;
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

    /// May something fetched from `u` earlier (the image cache) still be
    /// served? Only if a request to it would be allowed now: the policy may
    /// have tightened since (a second account, other allowed hosts). That is
    /// [`Guard::check_url`], and for a host name while private ranges are
    /// refused, its addresses checked as [`GuardedResolver`] does (one
    /// allowed address is enough). A name that doesn't resolve is refused
    /// then: it can't be told from a private host's name that resolves only
    /// where it did, and refusing costs a picture its host no longer serves
    /// anyway. A name is looked up at most once every [`KEPT_LOOKUP_FOR`],
    /// whether it resolved or not, and checks that arrive meanwhile wait for
    /// that one lookup (a grid of one host's pictures makes one); the policy
    /// is applied afresh every time. Otherwise names aren't looked up: the
    /// always-refused addresses never served anything to keep.
    /// Nor when `resolves_names` is false: requests go through a proxy
    /// that resolves names itself, so a request now would check only the
    /// URL too ([`crate::Fetcher::check_kept`]).
    pub async fn check_kept(&self, u: &url::Url, resolves_names: bool) -> Result<(), String> {
        self.check_url(u)?;
        let Some(url::Host::Domain(host)) = u.host() else {
            return Ok(());
        };
        if !resolves_names || !self.blocks_private() || self.host_allowed(host) {
            return Ok(());
        }
        let refused = || format!("Lumen doesn't connect to {host} (a refused address)");
        let addrs = self.kept_lookup(host).await.ok_or_else(refused)?;
        if addrs.iter().any(|&ip| self.allows(host, ip)) {
            Ok(())
        } else {
            Err(refused())
        }
    }

    /// `host`'s addresses for [`Guard::check_kept`], looked up lately or now
    /// (none if it doesn't resolve): one lookup at a time per name, which
    /// every check waiting for it shares.
    async fn kept_lookup(&self, host: &str) -> Option<Arc<[IpAddr]>> {
        let lookup = {
            let mut map = self
                .0
                .looked_up
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            match map.get(host) {
                // Under way, or recent enough.
                Some(lookup)
                    if lookup
                        .get()
                        .is_none_or(|(at, _)| at.elapsed() < KEPT_LOOKUP_FOR) =>
                {
                    lookup.clone()
                }
                _ => {
                    if map.len() >= KEPT_LOOKUPS {
                        // Lookups under way go on for those waiting on them.
                        map.clear();
                    }
                    let lookup = LookedUp::default();
                    map.insert(host.to_owned(), lookup.clone());
                    lookup
                }
            }
        };
        // Should the check that started it be cancelled, the next one
        // waiting takes the lookup over.
        let (_, addrs) = lookup
            .get_or_init(|| async {
                #[cfg(test)]
                self.0.lookups.fetch_add(1, Ordering::Relaxed);
                let name = host.to_owned();
                let addrs = tokio::task::spawn_blocking(move || {
                    (name.as_str(), 0)
                        .to_socket_addrs()
                        .map(|a| a.map(|a| a.ip()).collect::<Vec<_>>())
                })
                .await
                .ok()
                .and_then(Result::ok)
                .map(Arc::from);
                (Instant::now(), addrs)
            })
            .await;
        addrs.clone()
    }

    /// Makes every name [`Guard::check_kept`] remembers `by` older (tests).
    #[cfg(test)]
    fn age_kept_lookups(&self, by: Duration) {
        for lookup in self.0.looked_up.lock().unwrap().values_mut() {
            let (at, addrs) = lookup.get().expect("looked up").clone();
            let at = at.checked_sub(by).expect("the clock goes back that far");
            *lookup = Arc::new(tokio::sync::OnceCell::new_with(Some((at, addrs))));
        }
    }

    /// The resolver, ready for `ClientBuilder::dns_resolver`.
    pub fn resolver(&self) -> Arc<GuardedResolver> {
        Arc::new(GuardedResolver {
            guard: self.clone(),
        })
    }
}

fn v4_allowed(v: Ipv4Addr, block_private: bool) -> bool {
    let o = v.octets();
    let always_blocked = v.is_link_local()
        || v.is_unspecified()
        || v.is_broadcast()
        || v.is_multicast()
        || o[0] == 0
        // Reserved for future use (240.0.0.0/4, which includes broadcast).
        || o[0] >= 240
        // Alibaba Cloud's metadata service.
        || o == [100, 100, 100, 200];
    let private = v.is_loopback()
        || v.is_private()
        // Carrier-grade NAT (100.64.0.0/10), also used by Tailscale.
        || (o[0] == 100 && (o[1] & 0xc0) == 64)
        // IETF protocol assignments (192.0.0.0/24) and benchmarking
        // (198.18.0.0/15): never public, sometimes used inside networks.
        || (o[0] == 192 && o[1] == 0 && o[2] == 0)
        || (o[0] == 198 && (o[1] & 0xfe) == 18);
    !(always_blocked || block_private && private)
}

fn v6_allowed(v: Ipv6Addr, block_private: bool) -> bool {
    if let Some(v4) = v.to_ipv4_mapped() {
        return v4_allowed(v4, block_private);
    }
    let s = v.segments();
    let v4 = |a: u16, b: u16| Ipv4Addr::new((a >> 8) as u8, a as u8, (b >> 8) as u8, b as u8);
    // Addresses that embed an IPv4 one: NAT64 (64:ff9b::/96 and the local
    // 64:ff9b:1::/48), IPv4-translated (::ffff:0:a.b.c.d), 6to4 (2002::/16),
    // Teredo (2001::/32: the server, and the client stored inverted) and the
    // old IPv4-compatible form (::a.b.c.d).
    let nat64 = s[0] == 0x64 && s[1] == 0xff9b && (s[2..6] == [0; 4] || s[2] == 1);
    let translated = s[..4] == [0; 4] && s[4] == 0xffff && s[5] == 0;
    let compatible = s[..6] == [0; 6] && (s[6] != 0 || s[7] > 1);
    let embedded = if nat64 || translated || compatible {
        vec![v4(s[6], s[7])]
    } else if s[0] == 0x2002 {
        vec![v4(s[1], s[2])]
    } else if s[0] == 0x2001 && s[1] == 0 {
        vec![v4(s[2], s[3]), v4(!s[6], !s[7])]
    } else {
        vec![]
    };
    if embedded.into_iter().any(|a| !v4_allowed(a, block_private)) {
        return false;
    }
    let always_blocked = v.is_unicast_link_local()
        || v.is_unspecified()
        || v.is_multicast()
        // AWS's IPv6 metadata service.
        || v == Ipv6Addr::new(0xfd00, 0xec2, 0, 0, 0, 0, 0, 0x254);
    // Site-local (fec0::/10): deprecated, but still routed inside some
    // networks.
    let site_local = (s[0] & 0xffc0) == 0xfec0;
    let private = v.is_loopback() || v.is_unique_local() || site_local;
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
            "64:ff9b:1::a9fe:a9fe",
            "::ffff:0:a9fe:a9fe",
            "2002:a9fe:a9fe::1",
            "::169.254.169.254",
            // Teredo: server 169.254.169.254; client 169.254.169.254 inverted.
            "2001:0:a9fe:a9fe::1",
            "2001:0:5db8:1::5601:5601",
        ] {
            assert!(!ok(a, false), "{a}");
        }
        // Reserved and never-public IPv4 ranges.
        for a in ["240.0.0.1", "250.1.2.3"] {
            assert!(!ok(a, false), "{a}");
        }
        for a in ["192.0.0.8", "198.18.0.1", "198.19.255.1", "fec0::1"] {
            assert!(ok(a, false) && !ok(a, true), "{a}");
        }
        // Their public neighbours stay reachable.
        for a in ["192.0.2.1", "198.20.0.1", "2001:db8::1", "2001:4860::8888"] {
            assert!(ok(a, true), "{a}");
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

        for (v, want) in [
            (" TRUE ", PrivateNetworks::Block),
            ("on", PrivateNetworks::Block),
            ("block", PrivateNetworks::Block),
            ("no", PrivateNetworks::Allow),
            ("off", PrivateNetworks::Allow),
            ("", PrivateNetworks::Auto),
            ("Auto", PrivateNetworks::Auto),
        ] {
            assert_eq!(PrivateNetworks::from_setting(v), Ok(want), "{v}");
        }
        for typo in ["ture", "blok", "enabled"] {
            assert!(PrivateNetworks::from_setting(typo).is_err(), "{typo}");
        }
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
        // Only on the instance's port.
        assert!(g.check_url(&url("http://rsshub:1200/x")).is_ok());
        assert!(g.check_url(&url("http://rsshub:5432/")).is_err());
        assert!(g.check_url(&url("http://rsshub/")).is_err());
        assert!(g.check_url(&url("http://[fd00::2]:22/")).is_err());
        // An operator-allowed host keeps every port; with private networks
        // allowed, ports don't matter.
        let open = Guard::new(PrivateNetworks::Block, ["rsshub"]);
        open.set_rsshub_instances(["http://rsshub:1200"]);
        assert!(open.check_url(&url("http://rsshub:8080/")).is_ok());
        let allow = Guard::new(PrivateNetworks::Allow, [""; 0]);
        allow.set_rsshub_instances(["http://rsshub:1200"]);
        assert!(allow.check_url(&url("http://rsshub:8080/")).is_ok());
        // Default ports count: https://hub.example is port 443.
        g.set_rsshub_instances(["https://hub.example"]);
        assert!(g.check_url(&url("https://hub.example/a")).is_ok());
        assert!(g.check_url(&url("https://hub.example:8443/a")).is_err());
        // Replacing the list drops the old instances.
        g.set_rsshub_instances([]);
        assert!(!g.allows("rsshub", "172.18.0.3".parse().unwrap()));
    }

    #[tokio::test]
    async fn kept_content_follows_the_policy_as_it_is_now() {
        let guard = Guard::new(PrivateNetworks::Auto, [""; 0]);
        guard.set_multi_user(false);
        for u in ["http://localhost:8080/a.jpg", "http://192.168.1.10/a.jpg"] {
            assert!(guard.check_kept(&url(u), true).await.is_ok(), "{u}");
        }
        // A second account: private addresses, by name too, are refused.
        guard.set_multi_user(true);
        for u in [
            "http://localhost:8080/a.jpg",
            "http://192.168.1.10/a.jpg",
            "http://169.254.169.254/a.jpg",
            // Not resolving: refused, it may have been private.
            "http://nowhere.invalid/a.jpg",
        ] {
            assert!(guard.check_kept(&url(u), true).await.is_err(), "{u}");
        }
        assert!(
            guard
                .check_kept(&url("https://93.184.216.34/"), true)
                .await
                .is_ok()
        );
        // The policy applies afresh even to a name looked up lately.
        guard.set_multi_user(false);
        assert!(
            guard
                .check_kept(&url("http://localhost/"), true)
                .await
                .is_ok()
        );
        // Hosts the operator allows stay allowed.
        let allowed = Guard::new(PrivateNetworks::Block, ["localhost"]);
        assert!(
            allowed
                .check_kept(&url("http://localhost/"), true)
                .await
                .is_ok()
        );
    }

    /// A name that doesn't resolve (a lapsed domain a whole Pictures grid
    /// comes from) is looked up once, not once a tile: concurrent checks
    /// wait for one lookup, and its failure is remembered like an answer.
    /// Its pictures stay refused while private ranges are.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_name_is_looked_up_once_for_a_grid_even_when_it_fails() {
        let guard = Guard::new(PrivateNetworks::Block, [""; 0]);
        let lookups = || guard.0.lookups.load(Ordering::Relaxed);
        for host in ["lapsed.invalid", "localhost"] {
            let tiles: Vec<url::Url> = (0..50)
                .map(|i| url(&format!("http://{host}/{i}.jpg")))
                .collect();
            let before = lookups();
            let checked =
                futures::future::join_all(tiles.iter().map(|u| guard.check_kept(u, true))).await;
            assert!(checked.iter().all(Result::is_err), "{host}");
            assert_eq!(lookups() - before, 1, "{host}: one lookup for the grid");
            // Scrolling back within the minute looks nothing up.
            assert!(guard.check_kept(&tiles[0], true).await.is_err());
            assert_eq!(lookups() - before, 1, "{host}: remembered");
        }
        // Remembered for a while only: looked up again once that is over.
        guard.age_kept_lookups(KEPT_LOOKUP_FOR);
        let before = lookups();
        assert!(
            guard
                .check_kept(&url("http://lapsed.invalid/0.jpg"), true)
                .await
                .is_err()
        );
        assert_eq!(lookups() - before, 1);
    }

    #[tokio::test]
    async fn resolver_drops_refused_addresses() {
        let blocked = Guard::new(PrivateNetworks::Block, [""; 0]);
        let name: Name = "localhost".parse().unwrap();
        assert!(blocked.resolver().resolve(name).await.is_err());

        let open = Guard::new(PrivateNetworks::Allow, [""; 0]);
        let name: Name = "localhost".parse().unwrap();
        let addrs: Vec<_> = open.resolver().resolve(name).await.unwrap().collect();
        assert!(!addrs.is_empty() && addrs.iter().all(|a| a.ip().is_loopback()));
    }
}
