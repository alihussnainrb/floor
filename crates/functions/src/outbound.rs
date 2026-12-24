//! Where an instance may connect: anywhere on the internet, or only the hosts its release lists
//! (`outbound`).

use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use crate::logs::Log;

/// What functions can't reach: this server, its network and its cloud's metadata.
pub(crate) const PRIVATE: [&str; 12] = [
    "0.0.0.0/8",
    "127.0.0.0/8",
    "10.0.0.0/8",
    "172.16.0.0/12",
    "192.168.0.0/16",
    "100.64.0.0/10",
    "169.254.0.0/16",
    "224.0.0.0/4",
    "::/127",
    "fc00::/7",
    "fe80::/10",
    "ff00::/8",
];
/// A name that doesn't resolve sooner mustn't keep an instance from starting.
const RESOLVE_WITHIN: Duration = Duration::from_secs(3);

/// An outbound list as systemd and the sandbox need it.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Outbound {
    /// Addresses and networks.
    pub allow: Vec<String>,
    /// What the listed names are, for the sandbox's `/etc/hosts`.
    pub names: Vec<(String, Ipv4Addr)>,
    /// Listed, but private: this server's network isn't for functions.
    private: Vec<String>,
    unknown: Vec<String>,
}

impl Outbound {
    /// The list with its names resolved, as they are now.
    pub async fn resolve(hosts: &[String]) -> Self {
        let found = futures_util::future::join_all(hosts.iter().map(|h| look_up(h.trim()))).await;
        let mut o = Self::default();
        for (host, found) in hosts.iter().zip(found) {
            o.add(host.trim(), found);
        }
        o.allow.sort();
        o.allow.dedup();
        o
    }

    fn add(&mut self, host: &str, found: Found) {
        match found {
            Found::Net if is_public(host) => self.allow.push(host.to_owned()),
            Found::Net => self.private.push(host.to_owned()),
            Found::Name(all) if all.is_empty() => self.unknown.push(host.to_owned()),
            Found::Name(all) => {
                let name = host.split(':').next().unwrap_or(host);
                for a in all {
                    // The sandbox's network has no IPv6.
                    let IpAddr::V4(v4) = a.to_canonical() else {
                        continue;
                    };
                    if is_public(&v4.to_string()) {
                        self.allow.push(v4.to_string());
                        self.names.push((name.to_owned(), v4));
                    } else {
                        self.private.push(format!("{name} ({v4})"));
                    }
                }
            }
        }
    }

    pub fn tell(&self, hosts: &[String], log: &Log) {
        log.floor(&format!("Outbound only to {}", hosts.join(", ")));
        if !self.private.is_empty() {
            log.floor(&format!(
                "Not to {}: functions don't reach private addresses",
                self.private.join(", ")
            ));
        }
        if !self.unknown.is_empty() {
            log.floor(&format!(
                "Not to {}: no such name, or no answer from the name server",
                self.unknown.join(", ")
            ));
        }
    }
}

enum Found {
    /// It's an address or a network itself.
    Net,
    Name(Vec<IpAddr>),
}

async fn look_up(host: &str) -> Found {
    if range(host).is_some() {
        return Found::Net;
    }
    let name = if host.contains(':') {
        host.to_owned()
    } else {
        format!("{host}:443")
    };
    match tokio::time::timeout(RESOLVE_WITHIN, tokio::net::lookup_host(name)).await {
        Ok(Ok(a)) => Found::Name(a.map(|a| a.ip()).collect()),
        _ => Found::Name(Vec::new()),
    }
}

/// An address or network, as a range of addresses. IPv4 written as IPv6 is IPv4.
fn range(net: &str) -> Option<(bool, u128, u128)> {
    let (a, bits) = net
        .split_once('/')
        .map_or((net, None), |(a, b)| (a, Some(b)));
    let (a, mapped) = match a.parse::<IpAddr>().ok()? {
        IpAddr::V6(a) => a
            .to_ipv4_mapped()
            .map_or((IpAddr::V6(a), 0), |a| (IpAddr::V4(a), 96)),
        a => (a, 0),
    };
    let (v4, n, width) = match a {
        IpAddr::V4(a) => (true, u128::from(a.to_bits()), 32),
        IpAddr::V6(a) => (false, a.to_bits(), 128),
    };
    let bits = match bits {
        // `::ffff:0:0/90` is wider than IPv4: all of it.
        Some(b) => b.parse::<u32>().ok()?.saturating_sub(mapped).min(width),
        None => width,
    };
    let rest = 1_u128
        .checked_shl(width - bits)
        .map_or(u128::MAX, |n| n - 1);
    Some((v4, n & !rest, n | rest))
}

/// Whether nothing private is in it: systemd's `IPAddressAllow` goes over every `IPAddressDeny`.
fn is_public(net: &str) -> bool {
    range(net).is_some_and(|(v4, from, to)| {
        PRIVATE
            .iter()
            .filter_map(|n| range(n))
            .all(|p| p.0 != v4 || to < p.1 || from > p.2)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn an_outbound_list_opens_nothing_private() {
        let v = |a: &[&str]| a.iter().map(ToString::to_string).collect::<Vec<_>>();
        let o = Outbound::resolve(&v(&[
            "93.184.215.14",
            "2606:2800:21f::/48",
            "8.8.8.0/24",
            "9.0.0.0/8",
            // Private, in every way of writing it.
            "127.0.0.1",
            "10.0.0.0/8",
            "10.1.2.3",
            "172.16.0.0/11",
            "0.0.0.0/0",
            "169.254.169.254",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.0/104",
            "::1",
            "::/0",
            "fd00:ec2::254",
        ]))
        .await;
        assert_eq!(
            o.allow,
            [
                "2606:2800:21f::/48",
                "8.8.8.0/24",
                "9.0.0.0/8",
                "93.184.215.14",
            ]
        );
        assert_eq!((o.private.len(), o.names.len()), (11, 0));
    }

    #[test]
    fn a_name_is_what_it_resolved_to() {
        let ip = |a: &str| a.parse::<IpAddr>().unwrap();
        let mut o = Outbound::default();
        o.add(
            "api.example.com:8443",
            Found::Name(vec![ip("93.184.215.14"), ip("2606:2800:21f::1")]),
        );
        // A name of one's own that says the server's network.
        o.add("in.example.com", Found::Name(vec![ip("10.0.0.7")]));
        o.add("nowhere.example.com", Found::Name(vec![]));
        assert_eq!(o.allow, ["93.184.215.14"]);
        let named = ("api.example.com".into(), "93.184.215.14".parse().unwrap());
        assert_eq!(o.names, [named]);
        assert_eq!(o.private, ["in.example.com (10.0.0.7)"]);
        assert_eq!(o.unknown, ["nowhere.example.com"]);
    }
}
