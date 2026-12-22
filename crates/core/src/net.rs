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
    if !url.parses() {
        return Err("not a URL with a host".into());
    }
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

/// Finding an IP-address host exactly as the HTTP client (reqwest, WHATWG rules) will.
pub mod url_lite {
    use std::net::IpAddr;

    pub struct Url<'a>(pub &'a str);

    impl Url<'_> {
        /// The host when it is an IP address, read the way the HTTP client will read it
        /// (WHATWG): `http://127.1/`, `http://2130706433/` and `http://0x7f.0.0.1/` are all
        /// 127.0.0.1, and `\` counts as `/`.
        pub fn host_ip(&self) -> Option<IpAddr> {
            let url = reqwest::Url::parse(self.0).ok()?;
            let host = url.host_str()?;
            host.trim_start_matches('[')
                .trim_end_matches(']')
                .parse()
                .ok()
        }

        /// Whether the HTTP client can parse it at all.
        pub fn parses(&self) -> bool {
            reqwest::Url::parse(self.0).is_ok_and(|u| u.host_str().is_some())
        }
    }
}

/// At most `max` bytes of a response, as text, and the rest is dropped. For answers from
/// addresses projects choose: read whole, one could be made to fill floord's memory.
pub async fn text_up_to(mut res: reqwest::Response, max: usize) -> String {
    let mut body = Vec::new();
    while body.len() < max {
        match res.chunk().await {
            Ok(Some(chunk)) => {
                let room = max - body.len();
                body.extend_from_slice(&chunk[..chunk.len().min(room)]);
            }
            _ => break,
        }
    }
    String::from_utf8_lossy(&body).into_owned()
}

/// `Gateway%20down` → `Gateway down`. Anything that isn't `%` and two hex digits stays as it is.
pub fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let hex = |at: usize| b.get(at).and_then(|c| (*c as char).to_digit(16));
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && let (Some(high), Some(low)) = (hex(i + 1), hex(i + 2))
        {
            out.push((high * 16 + low) as u8);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn percent_decoding() {
        for (from, to) in [
            ("Gateway%20down", "Gateway down"),
            ("/%C3%A9.html", "/é.html"),
            // Not two hex digits, even where the next bytes are half of a character.
            ("/%aé", "/%aé"),
            ("100% %+1 %2", "100% %+1 %2"),
        ] {
            assert_eq!(percent_decode(from), to);
        }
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
        // The forms the HTTP client reads as an IP address are caught too.
        for sneaky in [
            "http://127.1/",
            "http://2130706433/",
            "http://0x7f.0.0.1/",
            "http://017700000001/",
            "http://2852039166/latest/meta-data/",
            r"http://127.0.0.1\@hooks.example.com/",
            "http://[::ffff:127.0.0.1]/",
        ] {
            assert!(
                check_url(&url_lite::Url(sneaky)).is_err(),
                "{sneaky} should be refused"
            );
        }
        assert!(check_url(&url_lite::Url("not a url")).is_err());
    }
}
