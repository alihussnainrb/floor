//! Outbound requests to addresses someone else chose (webhook endpoints, workers' HTTP calls):
//! only public internet addresses, never floord's own network, the host, or a cloud's metadata
//! service.
//!
//! [`PublicResolver`] resolves a name once and returns only public addresses, and reqwest then
//! connects to exactly those, so a name that answers differently a moment later (DNS rebinding)
//! can't slip a private address past the check. URLs that name an IP address skip DNS, so
//! [`check_url`] refuses private ones up front.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

/// Whether `ip` is an ordinary public internet address.
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => public_v4(v4),
        IpAddr::V6(v6) => public_v6(v6),
    }
}

fn public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_documentation()
        || ip.is_multicast()
        || a == 0 // "this network"
        || (a == 100 && (64..128).contains(&b)) // carrier-grade NAT
        || (a == 192 && b == 0 && c == 0) // IETF protocol assignments
        || (a == 198 && (b == 18 || b == 19)) // benchmarking
        || a >= 240) // reserved
}

fn public_v6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return public_v4(v4);
    }
    let s = ip.segments();
    // IPv4-compatible (::a.b.c.d), NAT64 (64:ff9b::/96) and 6to4 (2002::/16) carry an IPv4
    // address that may be private.
    if s[..6] == [0; 6] && !ip.is_loopback() && !ip.is_unspecified() {
        return public_v4(Ipv4Addr::new(
            (s[6] >> 8) as u8,
            s[6] as u8,
            (s[7] >> 8) as u8,
            s[7] as u8,
        ));
    }
    if s[0] == 0x64 && s[1] == 0xff9b {
        return public_v4(Ipv4Addr::new(
            (s[6] >> 8) as u8,
            s[6] as u8,
            (s[7] >> 8) as u8,
            s[7] as u8,
        ));
    }
    if s[0] == 0x2002 {
        return public_v4(Ipv4Addr::new(
            (s[1] >> 8) as u8,
            s[1] as u8,
            (s[2] >> 8) as u8,
            s[2] as u8,
        ));
    }
    !(ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_multicast()
        || (s[0] & 0xfe00) == 0xfc00 // unique local
        || (s[0] & 0xffc0) == 0xfe80 // link-local
        || (s[0] == 0x2001 && s[1] == 0x0db8)) // documentation
}

/// Refuses a URL whose host is a private IP address (names are checked when resolved).
pub fn check_url(url: &url_lite::Url) -> Result<(), String> {
    match url.host_ip() {
        Some(ip) if !is_public(ip) => Err(format!(
            "{ip} is not a public internet address; Floor doesn't send requests to private networks"
        )),
        _ => Ok(()),
    }
}

/// A reqwest resolver that returns only public addresses (and fails when a name has none).
#[derive(Debug, Clone, Copy, Default)]
pub struct PublicResolver;

impl reqwest::dns::Resolve for PublicResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_owned();
        Box::pin(async move {
            let addrs: Vec<SocketAddr> =
                tokio::net::lookup_host((host.as_str(), 0)).await?.collect();
            let public: Vec<SocketAddr> = addrs.into_iter().filter(|a| is_public(a.ip())).collect();
            if public.is_empty() {
                return Err(format!(
                    "{host} resolves to no public internet address; Floor doesn't send requests to private networks"
                )
                .into());
            }
            Ok(Box::new(public.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

/// Just enough URL parsing to find an IP-address host, without a URL crate in core.
pub mod url_lite {
    use std::net::IpAddr;

    pub struct Url<'a>(pub &'a str);

    impl Url<'_> {
        /// The host when it is an IP address (`http://10.0.0.1:8080/x`, `http://[::1]/`).
        pub fn host_ip(&self) -> Option<IpAddr> {
            let rest = self.0.split_once("://")?.1;
            let authority = rest.split(['/', '?', '#']).next()?;
            let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
            let host = if let Some(v6) = host.strip_prefix('[') {
                v6.split(']').next()?
            } else {
                host.rsplit_once(':').map_or(host, |(h, _)| h)
            };
            host.parse().ok()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn private_addresses_are_refused() {
        for p in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "0.1.2.3",
            "224.0.0.1",
            "255.255.255.255",
            "::1",
            "::",
            "fc00::1",
            "fe80::1",
            "::ffff:127.0.0.1",
            "::127.0.0.1",
            "64:ff9b::a9fe:a9fe",
            "2002:7f00:1::",
        ] {
            assert!(!is_public(ip(p)), "{p} should be refused");
        }
        for p in [
            "1.1.1.1",
            "8.8.8.8",
            "2606:4700:4700::1111",
            "::ffff:1.1.1.1",
        ] {
            assert!(is_public(ip(p)), "{p} is public");
        }
    }

    #[test]
    fn ip_hosts_in_urls() {
        let u = |s| url_lite::Url(s).host_ip();
        assert_eq!(u("http://10.0.0.1:8080/x"), Some(ip("10.0.0.1")));
        assert_eq!(u("https://[::1]/hook"), Some(ip("::1")));
        assert_eq!(u("https://user@127.0.0.1/"), Some(ip("127.0.0.1")));
        assert_eq!(u("https://hooks.example.com/x"), None);
        assert!(check_url(&url_lite::Url("http://169.254.169.254/latest")).is_err());
        assert!(check_url(&url_lite::Url("https://hooks.example.com/x")).is_ok());
    }
}
