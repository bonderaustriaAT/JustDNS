// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A small SSRF guard for server-side outbound HTTP (list feeds, webhooks).
//!
//! Any URL the operator can enter is fetched by the node itself, so a hostile or
//! mistyped URL could aim the request at the cloud metadata endpoint
//! (`169.254.169.254`) or another never-legitimate address. This refuses those
//! while deliberately still allowing loopback and private LAN — a self-hosted
//! blocklist mirror or a local ntfy/Gotify on the operator's own network is a
//! normal setup. One policy, shared by every outbound-fetch path, so the node
//! never guards one surface and leaves another open.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs};
use std::sync::OnceLock;
use std::time::Duration;

use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};

/// Whether `url`'s host is a destination the node must never fetch: the
/// link-local range (which carries the `169.254.169.254` cloud metadata endpoint
/// and IPv6 `fe80::/10`), the unspecified address, or the IPv4 broadcast address.
/// A hostname is resolved and every address it maps to is checked, so a name that
/// points at the metadata endpoint is caught too. A host that cannot be resolved
/// is allowed through, so the real request fails with its own error rather than
/// being silently swallowed here. Loopback and private ranges are allowed on
/// purpose.
pub fn host_is_disallowed(url: &str) -> bool {
    let Some(host) = host_of(url) else {
        return false;
    };
    if let Ok(ip) = host.parse::<IpAddr>() {
        return is_disallowed_ip(ip);
    }
    match (host.as_str(), 0u16).to_socket_addrs() {
        Ok(addrs) => addrs.map(|addr| addr.ip()).any(is_disallowed_ip),
        Err(_) => false,
    }
}

/// Cloud metadata endpoints outside link-local: Alibaba, Azure wireserver.
const METADATA_V4: [Ipv4Addr; 2] = [
    Ipv4Addr::new(100, 100, 100, 200),
    Ipv4Addr::new(168, 63, 129, 16),
];
/// AWS IPv6 metadata endpoint.
const METADATA_V6: Ipv6Addr = Ipv6Addr::new(0xfd00, 0xec2, 0, 0, 0, 0, 0, 0x254);

/// Whether an address is a never-legitimate outbound destination: link-local
/// (includes the cloud metadata endpoint and IPv6 `fe80::/10`), known metadata
/// endpoints, unspecified, or the IPv4 broadcast address. Loopback and private
/// ranges are intentionally allowed.
pub fn is_disallowed_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || METADATA_V4.contains(&v4)
        }
        IpAddr::V6(v6) => {
            // A dual-stack resolver (or a crafted literal) can present the metadata
            // endpoint as an IPv4-mapped address — `::ffff:169.254.169.254`. Unwrap
            // it and apply the IPv4 rules, so the block cannot be slipped past by
            // dressing an IPv4 address up as IPv6.
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_disallowed_ip(IpAddr::V4(v4));
            }
            v6.is_unspecified() || (v6.segments()[0] & 0xffc0) == 0xfe80 || v6 == METADATA_V6
        }
    }
}

/// Strict SSRF check: blocks everything [`is_disallowed_ip`] blocks plus
/// loopback and private/ULA ranges. Use this for user-triggered outbound
/// connections where the caller is not an admin (forwarding test, etc.).
pub fn is_ssrf_target(ip: IpAddr) -> bool {
    if is_disallowed_ip(ip) {
        return true;
    }
    match ip {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private(),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_ssrf_target(IpAddr::V4(v4));
            }
            v6.is_loopback() || (v6.segments()[0] & 0xfe00) == 0xfc00
        }
    }
}

/// Whether `url`'s host is an internal destination: everything
/// [`host_is_disallowed`] refuses plus loopback and private/ULA ranges. For URLs
/// the operator did not type — a subscription URL read out of a foreign Pi-hole
/// or AdGuard backup — so a crafted backup cannot aim the node at its own LAN.
/// A hostname is resolved and every address it maps to is checked; a host that
/// cannot be resolved is allowed through, so the real request fails with its own
/// error.
pub fn host_is_ssrf_target(url: &str) -> bool {
    let Some(host) = host_of(url) else {
        return false;
    };
    if let Ok(ip) = host.parse::<IpAddr>() {
        return is_ssrf_target(ip);
    }
    match (host.as_str(), 0u16).to_socket_addrs() {
        Ok(addrs) => addrs.map(|addr| addr.ip()).any(is_ssrf_target),
        Err(_) => false,
    }
}

/// Resolver that fails when any resolved address is disallowed. The connector
/// only dials what this returns, so a rebinding DNS answer between the URL
/// check and the connect cannot reach a metadata address.
#[derive(Debug, Default)]
struct GuardedResolver {
    inner: DefaultResolver,
    strict: bool,
}

impl Resolver for GuardedResolver {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        config: &ureq::config::Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let addrs = self.inner.resolve(uri, config, timeout)?;
        check_resolved(&addrs, self.strict)?;
        Ok(addrs)
    }
}

fn check_resolved(addrs: &[SocketAddr], strict: bool) -> Result<(), ureq::Error> {
    let dominated = |ip: IpAddr| if strict { is_ssrf_target(ip) } else { is_disallowed_ip(ip) };
    if addrs.iter().any(|addr| dominated(addr.ip())) {
        return Err(ureq::Error::Io(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "destination resolves to a disallowed address",
        )));
    }
    Ok(())
}

/// Agent for an outbound path outside this crate, with its own timeout.
/// Follows up to 5 redirects; each hop is resolved through [`GuardedResolver`]
/// so a redirect to a metadata address is still blocked. One policy for every
/// outbound way out of the node.
pub fn guarded_agent_with(timeout: Duration) -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .max_redirects(5)
        .user_agent(concat!("JustDNS/", env!("CARGO_PKG_VERSION")))
        .build();
    ureq::Agent::with_parts(config, DefaultConnector::new(), GuardedResolver::default())
}

/// Shared agent for outbound feed fetches: global timeout, up to 5 redirects,
/// and only dials addresses checked by [`GuardedResolver`]. The timeout of the
/// first call wins.
pub fn guarded_agent(timeout: Duration) -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(timeout))
            .max_redirects(5)
            .user_agent(concat!("JustDNS/", env!("CARGO_PKG_VERSION")))
            .build();
        ureq::Agent::with_parts(config, DefaultConnector::new(), GuardedResolver::default())
    })
}

/// Strict agent: blocks loopback and private/ULA on every redirect hop and at
/// dial time. For feeds whose initial URL is public (non-admin subscriptions).
pub fn guarded_agent_strict(timeout: Duration) -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(timeout))
            .max_redirects(5)
            .user_agent(concat!("JustDNS/", env!("CARGO_PKG_VERSION")))
            .build();
        ureq::Agent::with_parts(
            config,
            DefaultConnector::new(),
            GuardedResolver { inner: DefaultResolver::default(), strict: true },
        )
    })
}

/// Extract the host from a URL without a URL-parser dependency: drop the scheme,
/// stop at the first `/`, `?` or `#`, drop any `user@`, unwrap an `[IPv6]`
/// literal, and strip a trailing `:port`. Returns `None` when no host is present.
fn host_of(url: &str) -> Option<String> {
    let after_scheme = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = after_scheme.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    if let Some(rest) = authority.strip_prefix('[') {
        return rest
            .split(']')
            .next()
            .filter(|h| !h.is_empty())
            .map(str::to_owned);
    }
    let host = authority.rsplit_once(':').map_or(authority, |(h, _)| h);
    (!host.is_empty()).then(|| host.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_and_link_local_are_disallowed() {
        assert!(host_is_disallowed(
            "http://169.254.169.254/latest/meta-data/"
        ));
        assert!(host_is_disallowed("http://169.254.1.1"));
        assert!(host_is_disallowed("http://0.0.0.0/x"));
        assert!(host_is_disallowed("http://[::ffff:169.254.169.254]/x"));
        assert!(host_is_disallowed("http://[fe80::1]/x"));
    }

    #[test]
    fn other_cloud_metadata_endpoints_are_disallowed() {
        assert!(host_is_disallowed("http://[fd00:ec2::254]/latest"));
        assert!(host_is_disallowed("http://100.100.100.200/latest"));
        assert!(host_is_disallowed("http://168.63.129.16/machine"));
        assert!(host_is_disallowed("http://[::ffff:168.63.129.16]/x"));
        assert!(!host_is_disallowed("http://100.100.100.100/x"));
        assert!(!host_is_disallowed("http://[fd00:ec2::253]/x"));
    }

    #[test]
    fn resolver_check_rejects_any_bad_address() {
        let good: SocketAddr = "203.0.113.7:80".parse().unwrap();
        let bad: SocketAddr = "169.254.169.254:80".parse().unwrap();
        assert!(check_resolved(&[good], false).is_ok());
        assert!(check_resolved(&[good, bad], false).is_err());
    }

    #[test]
    fn guarded_agent_refuses_metadata_without_pre_check() {
        // Resolver alone must refuse before any dial.
        let error = guarded_agent(Duration::from_secs(2))
            .get("http://169.254.169.254/latest/meta-data/")
            .call()
            .unwrap_err();
        assert!(error.to_string().contains("disallowed"), "{error}");
    }

    #[test]
    fn loopback_and_private_and_public_literals_are_allowed() {
        // Loopback and private LAN are allowed on purpose (self-hosted mirrors).
        assert!(!host_is_disallowed("http://127.0.0.1:8080/list.txt"));
        assert!(!host_is_disallowed("http://192.168.1.10/list.txt"));
        assert!(!host_is_disallowed("http://10.0.0.5/list.txt"));
        assert!(!host_is_disallowed("https://203.0.113.7/list.txt"));
    }

    #[test]
    fn ssrf_target_blocks_private_and_loopback() {
        assert!(is_ssrf_target("127.0.0.1".parse().unwrap()));
        assert!(is_ssrf_target("10.0.0.1".parse().unwrap()));
        assert!(is_ssrf_target("192.168.1.1".parse().unwrap()));
        assert!(is_ssrf_target("172.16.0.1".parse().unwrap()));
        assert!(is_ssrf_target("::1".parse().unwrap()));
        assert!(is_ssrf_target("fd00::1".parse().unwrap()));
        assert!(!is_ssrf_target("8.8.8.8".parse().unwrap()));
        assert!(!is_ssrf_target("1.1.1.1".parse().unwrap()));
    }

    #[test]
    fn a_url_with_no_host_is_allowed_to_fail_later() {
        assert!(!host_is_disallowed("not-a-url"));
    }

    #[test]
    fn strict_resolver_blocks_loopback() {
        let loopback: SocketAddr = "127.0.0.1:80".parse().unwrap();
        let private: SocketAddr = "192.168.1.1:80".parse().unwrap();
        let public: SocketAddr = "203.0.113.7:80".parse().unwrap();
        assert!(check_resolved(&[loopback], true).is_err());
        assert!(check_resolved(&[private], true).is_err());
        assert!(check_resolved(&[public], true).is_ok());
        // permissive lässt loopback+private durch
        assert!(check_resolved(&[loopback], false).is_ok());
        assert!(check_resolved(&[private], false).is_ok());
    }

    #[test]
    fn strict_agent_blocks_loopback_request() {
        let err = guarded_agent_strict(Duration::from_secs(2))
            .get("http://127.0.0.1:1/")
            .call()
            .unwrap_err();
        assert!(
            err.to_string().contains("disallowed"),
            "strict agent sollte Loopback blocken: {err}"
        );
    }

    #[test]
    fn strict_agent_blocks_private_request() {
        let err = guarded_agent_strict(Duration::from_secs(2))
            .get("http://192.168.255.255:1/")
            .call()
            .unwrap_err();
        assert!(
            err.to_string().contains("disallowed"),
            "strict agent sollte private IP blocken: {err}"
        );
    }
}
