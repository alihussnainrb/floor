//! Is an address connected? Floor looks each routed hostname up in public DNS (A, AAAA, CNAME,
//! and the zone's NS records) and compares the answers with this server: its public addresses
//! and floord's own hostname. The result says what to add or remove at the DNS provider, in the
//! provider's terms.
//!
//! Certificates wait for it: an address whose records don't point here isn't sent to Let's
//! Encrypt (it would fail, and failures count against its rate limits). Addresses not yet
//! connected are checked again every minute for the first hour, then every 10 minutes; the
//! moment one points here its certificate is requested.

use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::RwLock;
use std::time::{Duration, Instant};

use floor::api::{DomainCheck, DomainRecord, DomainState, GatewayDomains};
use floor_core::Result;
use hickory_resolver::TokioResolver;
use hickory_resolver::config::{NameServerConfigGroup, ResolverConfig, ResolverOpts};
use hickory_resolver::name_server::TokioConnectionProvider;
use hickory_resolver::proto::rr::{RData, RecordType};
use time::OffsetDateTime;

use crate::GatewayState;

/// Recheck a connected address this often.
const VALID_EVERY: Duration = Duration::from_secs(30 * 60);
/// Recheck one that isn't connected yet this often, for its first hour…
const PENDING_EVERY: Duration = Duration::from_secs(60);
/// …and then this often.
const PENDING_LATER: Duration = Duration::from_secs(10 * 60);
/// How long this server's own addresses are believed.
const SERVER_EVERY: Duration = Duration::from_secs(5 * 60);

/// This server, as DNS should name it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Server {
    /// floord's hostname (`floor.example.com`), when it is a DNS name.
    pub hostname: Option<String>,
    /// The hostname resolves straight to this server (not through a proxy), so a CNAME to it
    /// works.
    pub hostname_direct: bool,
    pub v4: Vec<Ipv4Addr>,
    pub v6: Vec<Ipv6Addr>,
}

impl Server {
    fn knows_addresses(&self) -> bool {
        !self.v4.is_empty() || !self.v6.is_empty()
    }

    fn owns(&self, ip: IpAddr) -> bool {
        match ip {
            IpAddr::V4(a) => self.v4.contains(&a),
            IpAddr::V6(a) => self.v6.contains(&a),
        }
    }
}

/// What public DNS answered for one hostname.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Answers {
    pub a: Vec<Ipv4Addr>,
    pub aaaa: Vec<Ipv6Addr>,
    /// The CNAME at the hostname itself, if any (without the trailing dot).
    pub cname: Option<String>,
    /// The zone, from the closest name with NS records.
    pub zone: Option<String>,
    pub nameservers: Vec<String>,
}

/// Where Floor asks about names: public DNS, or a stand-in in tests.
pub trait Names: Send + Sync {
    fn answers<'a>(&'a self, hostname: &'a str) -> Looked<'a, Answers>;
    /// The TXT records at `name`, asked of the zone's own `nameservers` when they're known: a
    /// public resolver goes on saying "no such record" for as long as the zone lets it, up to
    /// hours after someone looked too early.
    fn txt<'a>(&'a self, name: &'a str, nameservers: &'a [String]) -> Looked<'a, Vec<String>>;
}

pub type Looked<'a, T> =
    std::pin::Pin<Box<dyn Future<Output = std::result::Result<T, String>> + Send + 'a>>;

/// Cloudflare's and Google's public DNS.
pub(crate) struct PublicDns;

impl Names for PublicDns {
    fn answers<'a>(&'a self, hostname: &'a str) -> Looked<'a, Answers> {
        Box::pin(async move {
            let public = resolver();
            let mut ans = lookup(&public, hostname).await?;
            // Nothing there, says public DNS, which may have it from before the records were
            // made: the zone's own nameservers know.
            if ans.a.is_empty()
                && ans.aaaa.is_empty()
                && ans.cname.is_none()
                && let Some(zones) = zones_own(&public, &ans.nameservers).await
                && let Ok(now) = lookup(&zones, hostname).await
            {
                (ans.a, ans.aaaa, ans.cname) = (now.a, now.aaaa, now.cname);
                // Where the CNAME leads is another zone's to say.
                if let Some(to) = &ans.cname
                    && let Ok(there) = lookup(&public, to).await
                {
                    (ans.a, ans.aaaa) = (there.a, there.aaaa);
                }
            }
            Ok(ans)
        })
    }

    fn txt<'a>(&'a self, name: &'a str, nameservers: &'a [String]) -> Looked<'a, Vec<String>> {
        Box::pin(async move {
            let public = resolver();
            if let Some(zones) = zones_own(&public, nameservers).await
                && let Ok(found) = txt(&zones, name).await
            {
                return Ok(found);
            }
            txt(&public, name).await
        })
    }
}

/// A resolver that asks a zone's own nameservers.
async fn zones_own(public: &TokioResolver, nameservers: &[String]) -> Option<TokioResolver> {
    let mut servers = Vec::new();
    for ns in nameservers.iter().take(3) {
        if let Ok(found) = public.lookup_ip(format!("{}.", clean(ns))).await {
            // The zone's owner says who its nameservers are: never this network's.
            servers.extend(found.iter().filter(|ip| is_public(*ip)).take(2));
        }
    }
    (!servers.is_empty()).then(|| asking(NameServerConfigGroup::from_ips_clear(&servers, 53, true)))
}

async fn txt(resolver: &TokioResolver, name: &str) -> std::result::Result<Vec<String>, String> {
    empty_ok(
        resolver
            .txt_lookup(format!("{}.", clean(name)))
            .await
            // A long record comes in pieces that belong together.
            .map(|l| {
                l.iter()
                    .map(|t| {
                        let whole = t.txt_data().concat();
                        String::from_utf8_lossy(&whole).into_owned()
                    })
                    .collect()
            }),
    )
}

struct Entry {
    check: DomainCheck,
    at: Instant,
    /// When it was first seen not connected (for the slower rechecks after an hour).
    pending_since: Option<Instant>,
}

impl Entry {
    fn due(&self, now: Instant) -> bool {
        let every = match self.check.state {
            DomainState::Valid => VALID_EVERY,
            _ if self
                .pending_since
                .is_some_and(|t| now.duration_since(t) > Duration::from_secs(3600)) =>
            {
                PENDING_LATER
            }
            _ => PENDING_EVERY,
        };
        now.duration_since(self.at) >= every
    }
}

/// The last check of each hostname, and this server's addresses.
#[derive(Default)]
pub(crate) struct Domains {
    checks: RwLock<HashMap<String, Entry>>,
    server: tokio::sync::Mutex<Option<(Instant, Server)>>,
}

impl std::fmt::Debug for Domains {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Domains(..)")
    }
}

/// A resolver that asks public DNS (Cloudflare's and Google's), as Let's Encrypt and visitors
/// would, with no cache: a record just fixed shows at the next check.
fn resolver() -> TokioResolver {
    let mut servers = NameServerConfigGroup::cloudflare();
    servers.merge(NameServerConfigGroup::google());
    asking(servers)
}

fn asking(servers: NameServerConfigGroup) -> TokioResolver {
    let mut opts = ResolverOpts::default();
    opts.timeout = Duration::from_secs(3);
    opts.attempts = 2;
    opts.cache_size = 0;
    TokioResolver::builder_with_config(
        ResolverConfig::from_parts(None, vec![], servers),
        TokioConnectionProvider::default(),
    )
    .with_options(opts)
    .build()
}

pub(crate) fn clean(name: &str) -> String {
    name.trim_end_matches('.').to_ascii_lowercase()
}

/// `floor.example.com` from `https://floor.example.com:8443/x`, unless it's an address or a
/// local name.
pub fn hostname_of(url: &str) -> Option<String> {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    if host.starts_with('[') {
        return None;
    }
    let host = clean(host.split(':').next()?);
    let local = host == "localhost" || host.ends_with(".localhost") || host.ends_with(".local");
    if host.is_empty() || !host.contains('.') || local || host.parse::<IpAddr>().is_ok() {
        return None;
    }
    Some(host)
}

/// An address the internet can reach (not private, loopback or link-local).
fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => {
            !(a.is_private()
                || a.is_loopback()
                || a.is_link_local()
                || a.is_unspecified()
                || a.is_broadcast()
                || a.is_documentation()
                || (a.octets()[0] == 100 && (a.octets()[1] & 0xc0) == 64))
        }
        IpAddr::V6(a) => {
            let s = a.segments();
            !(a.is_loopback()
                || a.is_unspecified()
                || (s[0] & 0xfe00) == 0xfc00
                || (s[0] & 0xffc0) == 0xfe80
                || s[0] == 0x2001 && s[1] == 0x0db8)
        }
    }
}

/// Who hosts a zone's DNS, from its nameservers.
pub fn provider_name(nameservers: &[String]) -> Option<&'static str> {
    const KNOWN: &[(&str, &str)] = &[
        ("ns.cloudflare.com", "Cloudflare"),
        ("awsdns-", "Amazon Route 53"),
        ("domaincontrol.com", "GoDaddy"),
        ("registrar-servers.com", "Namecheap"),
        ("googledomains.com", "Google Cloud DNS"),
        ("google.com", "Google"),
        ("vercel-dns.com", "Vercel"),
        ("digitalocean.com", "DigitalOcean"),
        ("azure-dns.", "Azure DNS"),
        ("nsone.net", "NS1"),
        ("dnsimple", "DNSimple"),
        ("hetzner.com", "Hetzner"),
        ("hetzner.de", "Hetzner"),
        ("porkbun.com", "Porkbun"),
        ("name.com", "Name.com"),
        ("gandi.net", "Gandi"),
        ("ovh.net", "OVHcloud"),
        ("linode.com", "Akamai (Linode)"),
        ("netlify", "Netlify"),
        ("squarespacedns.com", "Squarespace"),
        ("wixdns.net", "Wix"),
        ("dns-parking.com", "Hostinger"),
        ("hostinger", "Hostinger"),
        ("ultradns", "UltraDNS"),
        ("dynect.net", "Oracle Dyn"),
        ("bluehost.com", "Bluehost"),
        ("namecheaphosting.com", "Namecheap"),
        ("he.net", "Hurricane Electric"),
        ("vultr.com", "Vultr"),
        ("ionos.", "IONOS"),
        ("ui-dns.", "IONOS"),
        ("dreamhost.com", "DreamHost"),
        ("worldnic.com", "Network Solutions"),
        ("dnsmadeeasy.com", "DNS Made Easy"),
        ("cloudns.net", "ClouDNS"),
    ];
    nameservers.iter().find_map(|ns| {
        let ns = clean(ns);
        KNOWN
            .iter()
            .find(|(needle, _)| ns.contains(needle))
            .map(|(_, name)| *name)
    })
}

pub(crate) fn rec(kind: &str, name: &str, value: impl ToString) -> DomainRecord {
    DomainRecord {
        kind: kind.to_owned(),
        name: name.to_owned(),
        value: value.to_string(),
    }
}

fn list_ips(ips: &[IpAddr]) -> String {
    let all: Vec<String> = ips.iter().map(ToString::to_string).collect();
    all.join(", ")
}

/// Compare what DNS answered for `hostname` with this server, and say what to change. Pure:
/// the lookups happen in [`lookup`].
pub fn judge(hostname: &str, ans: &Answers, server: &Server) -> DomainCheck {
    let hostname = clean(hostname);
    let zone = ans.zone.clone().unwrap_or_else(|| {
        let labels: Vec<&str> = hostname.split('.').collect();
        labels[labels.len().saturating_sub(2)..].join(".")
    });
    let apex = hostname == zone;
    let name = if apex {
        "@".to_owned()
    } else {
        hostname
            .strip_suffix(&format!(".{zone}"))
            .unwrap_or(&hostname)
            .to_owned()
    };
    let provider = provider_name(&ans.nameservers).map(str::to_owned);
    let at = provider
        .as_deref()
        .map_or_else(|| "your DNS provider".to_owned(), ToOwned::to_owned);

    let mut found = Vec::new();
    if let Some(c) = &ans.cname {
        found.push(rec("CNAME", &name, c));
    }
    found.extend(ans.a.iter().map(|ip| rec("A", &name, ip)));
    found.extend(ans.aaaa.iter().map(|ip| rec("AAAA", &name, ip)));

    // The records to suggest: a CNAME to floord's hostname for a subdomain (it follows the
    // server if its address changes), else A (and AAAA) records.
    let addresses: Vec<DomainRecord> = server
        .v4
        .iter()
        .map(|ip| rec("A", &name, ip))
        .chain(server.v6.iter().map(|ip| rec("AAAA", &name, ip)))
        .collect();
    let cname_to = server
        .hostname
        .as_ref()
        .filter(|h| !apex && server.hostname_direct && **h != hostname);
    let (records, alternative) = match cname_to {
        Some(h) => (vec![rec("CNAME", &name, h)], addresses),
        None => (addresses, vec![]),
    };

    let ips: Vec<IpAddr> = ans
        .a
        .iter()
        .copied()
        .map(IpAddr::V4)
        .chain(ans.aaaa.iter().copied().map(IpAddr::V6))
        .collect();
    let to_us = ans.cname.as_deref().map(clean).is_some_and(|c| {
        server
            .hostname
            .as_deref()
            .is_some_and(|h| h == c && server.hostname_direct)
    });
    let stray: Vec<IpAddr> = ips.iter().copied().filter(|ip| !server.owns(*ip)).collect();
    let proxied = stray.iter().any(|ip| crate::is_cloudflare(*ip));
    let mut remove = Vec::new();

    let (state, message) = if ips.is_empty() && ans.cname.is_none() {
        let what = if records.is_empty() {
            format!(
                "Point it at this server at {at}. (Floor doesn't know this server's public address, so it can't show the record: set gateway.public_ips in floord's config.)"
            )
        } else {
            format!(
                "Add the record below at {at}; Floor checks again every minute and gets its certificate as soon as it points here."
            )
        };
        (
            DomainState::PendingDns,
            format!("{hostname} has no DNS records yet. {what}"),
        )
    } else if to_us || (stray.is_empty() && !ips.is_empty() && server.knows_addresses()) {
        (
            DomainState::Valid,
            format!("{hostname} points at this server."),
        )
    } else if proxied {
        (
            DomainState::Proxied,
            format!(
                "Cloudflare's proxy answers for {hostname}, so visitors reach Cloudflare first. Set the record to DNS only (the grey cloud) so it points straight here and Floor can get its certificate."
            ),
        )
    } else if !server.knows_addresses() && !server.hostname_direct {
        (
            DomainState::Unknown,
            format!(
                "{hostname} points to {}. Floor doesn't know this server's public address, so it can't tell whether that's here: set gateway.public_ips in floord's config.",
                list_ips(&ips)
            ),
        )
    } else {
        // Records point somewhere else: say which to remove. Through a CNAME the A records
        // belong to its target, so it is the CNAME that goes.
        match &ans.cname {
            Some(c) => remove.push(rec("CNAME", &name, c)),
            None => remove.extend(
                found
                    .iter()
                    .filter(|r| {
                        r.value
                            .parse::<IpAddr>()
                            .is_ok_and(|ip| stray.contains(&ip))
                    })
                    .cloned(),
            ),
        }
        let v4_ok = ans.a.iter().any(|a| server.v4.contains(a));
        let message = if v4_ok && ans.cname.is_none() && stray.iter().all(IpAddr::is_ipv6) {
            format!(
                "{hostname} points here over IPv4, but its AAAA record sends IPv6 visitors to {}. Let's Encrypt tries IPv6 first, so remove that record at {at}.",
                list_ips(&stray)
            )
        } else if ans.cname.is_some() && ips.is_empty() {
            format!(
                "{hostname} is a CNAME to {}, which doesn't point at this server. Replace it with the record below at {at}.",
                ans.cname.as_deref().unwrap_or_default()
            )
        } else {
            format!(
                "{hostname} points to {}, not this server. Replace its records at {at} with the one below.",
                list_ips(&stray)
            )
        };
        (DomainState::WrongRecords, message)
    };

    DomainCheck {
        hostname,
        state,
        zone: Some(zone),
        apex,
        provider,
        nameservers: ans.nameservers.iter().map(|n| clean(n)).collect(),
        found,
        records,
        alternative,
        remove,
        message,
        error: None,
        checked_at: OffsetDateTime::now_utc(),
    }
}

/// No such name, or no records of that type: an empty answer, not a failure.
fn empty_ok<T>(
    r: std::result::Result<Vec<T>, hickory_resolver::ResolveError>,
) -> std::result::Result<Vec<T>, String> {
    match r {
        Ok(v) => Ok(v),
        Err(e) if e.is_no_records_found() || e.is_nx_domain() => Ok(Vec::new()),
        Err(e) => Err(e.to_string()),
    }
}

/// Ask public DNS about `hostname`.
pub async fn lookup(
    resolver: &TokioResolver,
    hostname: &str,
) -> std::result::Result<Answers, String> {
    let fqdn = format!("{}.", clean(hostname));
    let (a, aaaa, cname) = tokio::join!(
        async {
            empty_ok(
                resolver
                    .ipv4_lookup(fqdn.as_str())
                    .await
                    .map(|l| l.iter().map(|a| a.0).collect()),
            )
        },
        async {
            empty_ok(
                resolver
                    .ipv6_lookup(fqdn.as_str())
                    .await
                    .map(|l| l.iter().map(|a| a.0).collect()),
            )
        },
        async {
            empty_ok(
                resolver
                    .lookup(fqdn.as_str(), RecordType::CNAME)
                    .await
                    .map(|l| {
                        l.record_iter()
                            .filter(|r| clean(&r.name().to_utf8()) == clean(hostname))
                            .filter_map(|r| match r.data() {
                                RData::CNAME(c) => Some(clean(&c.0.to_utf8())),
                                _ => None,
                            })
                            .collect::<Vec<_>>()
                    }),
            )
        },
    );
    let mut ans = Answers {
        a: a?,
        aaaa: aaaa?,
        cname: cname?.into_iter().next(),
        ..Answers::default()
    };
    // The zone: the closest name with NS records of its own (records named for it, not a
    // CNAME target's).
    let host = clean(hostname);
    let labels: Vec<&str> = host.split('.').collect();
    for i in 0..labels.len().saturating_sub(1) {
        let candidate = labels[i..].join(".");
        let Ok(l) = resolver
            .lookup(format!("{candidate}."), RecordType::NS)
            .await
        else {
            continue;
        };
        let ns: Vec<String> = l
            .record_iter()
            .filter(|r| clean(&r.name().to_utf8()) == candidate)
            .filter_map(|r| match r.data() {
                RData::NS(n) => Some(clean(&n.0.to_utf8())),
                _ => None,
            })
            .collect();
        if !ns.is_empty() {
            ans.zone = Some(candidate);
            ans.nameservers = ns;
            break;
        }
    }
    Ok(ans)
}

impl Domains {
    /// This server: `gateway.public_ips`, plus what floord's own hostname resolves to (unless
    /// that's a proxy's address).
    pub(crate) async fn server(&self, state: &GatewayState) -> Server {
        let mut cached = self.server.lock().await;
        if let Some((at, s)) = cached.as_ref()
            && at.elapsed() < SERVER_EVERY
        {
            return s.clone();
        }
        let mut s = Server {
            hostname: state.config.points_at().map(str::to_owned),
            ..Server::default()
        };
        let push = |ip: IpAddr, s: &mut Server| match ip {
            IpAddr::V4(a) if !s.v4.contains(&a) => s.v4.push(a),
            IpAddr::V6(a) if !s.v6.contains(&a) => s.v6.push(a),
            _ => {}
        };
        for ip in &state.config.public_ips {
            push(*ip, &mut s);
        }
        if let Some(h) = &s.hostname.clone() {
            match state.names().answers(h).await {
                Ok(ans) => {
                    let ips: Vec<IpAddr> = ans
                        .a
                        .iter()
                        .copied()
                        .map(IpAddr::V4)
                        .chain(ans.aaaa.iter().copied().map(IpAddr::V6))
                        .filter(|ip| is_public(*ip) && !crate::is_cloudflare(*ip))
                        .collect();
                    // Configured addresses win: the hostname counts only if it agrees.
                    let configured = !state.config.public_ips.is_empty();
                    s.hostname_direct = !ips.is_empty()
                        && (!configured
                            || ips.iter().any(|ip| state.config.public_ips.contains(ip)));
                    if !configured {
                        for ip in ips {
                            push(ip, &mut s);
                        }
                    }
                }
                Err(e) => {
                    tracing::debug!(hostname = %h, error = %e, "looking up floord's own hostname failed")
                }
            }
        }
        *cached = Some((Instant::now(), s.clone()));
        s
    }

    pub(crate) async fn forget_server(&self) {
        *self.server.lock().await = None;
    }

    pub(crate) fn cached(&self, hostname: &str) -> Option<DomainCheck> {
        self.checks
            .read()
            .expect("domains lock")
            .get(hostname)
            .map(|e| e.check.clone())
    }

    fn fresh_enough(&self, hostname: &str, max_age: Duration) -> Option<DomainCheck> {
        let map = self.checks.read().expect("domains lock");
        map.get(hostname)
            .filter(|e| e.at.elapsed() <= max_age)
            .map(|e| e.check.clone())
    }

    /// Look `hostname` up now and remember the result. Returns the check and whether it just
    /// became connected.
    pub(crate) async fn check(&self, state: &GatewayState, hostname: &str) -> (DomainCheck, bool) {
        let hostname = clean(hostname);
        let server = self.server(state).await;
        let names = state.names();
        let looked = tokio::time::timeout(Duration::from_secs(15), names.answers(&hostname))
            .await
            .unwrap_or_else(|_| Err("DNS didn't answer in 15 seconds".into()));
        let check = match looked {
            Ok(ans) => judge(&hostname, &ans, &server),
            Err(e) => {
                // Keep what was known; note why this check didn't finish.
                let mut c = self.cached(&hostname).unwrap_or_else(|| {
                    let mut c = judge(&hostname, &Answers::default(), &server);
                    c.state = DomainState::Unknown;
                    c.message = format!(
                        "Floor couldn't look {hostname} up in DNS just now; it tries again shortly."
                    );
                    c
                });
                c.error = Some(e);
                c.checked_at = OffsetDateTime::now_utc();
                c
            }
        };
        let now = Instant::now();
        let mut map = self.checks.write().expect("domains lock");
        let before = map.get(&hostname);
        let was_connected = before.is_some_and(|e| connected(e.check.state));
        let pending_since = if check.state == DomainState::Valid {
            None
        } else {
            before.and_then(|e| e.pending_since).or(Some(now))
        };
        let became = connected(check.state) && before.is_some() && !was_connected;
        map.insert(
            hostname,
            Entry {
                check: check.clone(),
                at: now,
                pending_since,
            },
        );
        (check, became)
    }

    /// Check every hostname that is due (or never checked), a few at a time. Returns the
    /// hostnames that just became connected.
    pub(crate) async fn refresh(&self, state: &GatewayState, hostnames: &[String]) -> Vec<String> {
        let now = Instant::now();
        let due: Vec<String> = {
            let map = self.checks.read().expect("domains lock");
            hostnames
                .iter()
                .filter(|h| !h.starts_with("*."))
                .filter(|h| map.get(h.as_str()).is_none_or(|e| e.due(now)))
                .cloned()
                .collect()
        };
        let mut became = Vec::new();
        for chunk in due.chunks(8) {
            let mut set = tokio::task::JoinSet::new();
            for h in chunk {
                let (s, h) = (state.clone(), h.clone());
                set.spawn(async move {
                    let (_, b) = s.domains.check(&s, &h).await;
                    b.then_some(h)
                });
            }
            while let Some(r) = set.join_next().await {
                if let Ok(Some(h)) = r {
                    became.push(h);
                }
            }
        }
        // Forget hostnames no longer routed.
        let keep: HashSet<&str> = hostnames.iter().map(String::as_str).collect();
        self.checks
            .write()
            .expect("domains lock")
            .retain(|h, _| keep.contains(h.as_str()));
        became
    }
}

/// Good enough to ask for a certificate: it points here, or Floor can't tell (a failed lookup
/// or an unknown server address shouldn't hold certificates back; Let's Encrypt will say).
pub(crate) fn connected(s: DomainState) -> bool {
    matches!(
        s,
        DomainState::Valid | DomainState::Proxied | DomainState::Unknown
    )
}

/// Whether the certificate for `hostname` may be requested now. Wildcards (DNS-01) and setups
/// with DNS checks off always may.
pub(crate) async fn ready_for_certificate(state: &GatewayState, hostname: &str) -> bool {
    if hostname.starts_with("*.") || !state.config.acme.as_ref().is_some_and(|a| a.check_dns) {
        return true;
    }
    let check = match state
        .domains
        .fresh_enough(hostname, Duration::from_secs(30))
    {
        Some(c) => c,
        None => state.domains.check(state, hostname).await.0,
    };
    connected(check.state)
}

/// The routed hostnames (enabled or not), for the console.
async fn routed(state: &GatewayState) -> Result<Vec<String>> {
    Ok(
        sqlx::query_scalar("SELECT DISTINCT hostname FROM gateway.routes ORDER BY hostname")
            .fetch_all(&state.db)
            .await?,
    )
}

/// Every routed address's DNS, checking those that are due.
pub async fn list(state: &GatewayState) -> Result<GatewayDomains> {
    if !state.config.acme.as_ref().is_some_and(|a| a.check_dns) {
        // Self-signed (development) or checks turned off: DNS doesn't decide anything.
        return Ok(summary(state, &Server::default(), vec![]));
    }
    let hostnames = routed(state).await?;
    let became = state.domains.refresh(state, &hostnames).await;
    if !became.is_empty() {
        crate::certs::retry_now(state, &became).await?;
    }
    let server = state.domains.server(state).await;
    let domains = hostnames
        .iter()
        .filter_map(|h| state.domains.cached(h))
        .collect();
    Ok(summary(state, &server, domains))
}

fn summary(state: &GatewayState, server: &Server, domains: Vec<DomainCheck>) -> GatewayDomains {
    GatewayDomains {
        hostname: server.hostname.clone(),
        addresses: server
            .v4
            .iter()
            .map(ToString::to_string)
            .chain(server.v6.iter().map(ToString::to_string))
            .collect(),
        checks_dns: state.config.acme.as_ref().is_some_and(|a| a.check_dns),
        domains,
    }
}

/// Check one address now (the console's refresh). When it points here and has no working
/// certificate, the certificate is requested at once.
pub async fn check_now(state: &GatewayState, hostname: &str) -> Result<DomainCheck> {
    let hostname = clean(hostname);
    if !routed(state).await?.contains(&hostname) {
        return Err(floor_core::Error::not_found(format!(
            "{hostname} isn't one of the gateway's addresses"
        )));
    }
    // A fresh look at this server too: its address may be what changed.
    state.domains.forget_server().await;
    let (check, _) = state.domains.check(state, &hostname).await;
    if connected(check.state) {
        crate::certs::retry_now(state, std::slice::from_ref(&hostname)).await?;
    }
    Ok(check)
}

/// Background: recheck the addresses that are due; request certificates for those that just
/// became connected.
pub(crate) fn spawn(state: GatewayState) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(30));
        loop {
            tick.tick().await;
            let hostnames = state.table().hostnames();
            let became = state.domains.refresh(&state, &hostnames).await;
            if !became.is_empty() {
                tracing::info!(hostnames = ?became, "addresses now point here; requesting certificates");
                if let Err(e) = crate::certs::retry_now(&state, &became).await {
                    tracing::warn!(error = %e, "scheduling certificates failed");
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server() -> Server {
        Server {
            hostname: Some("floor.example.com".into()),
            hostname_direct: true,
            v4: vec!["18.138.97.107".parse().unwrap()],
            v6: vec![],
        }
    }

    fn zone(z: &str, ns: &[&str]) -> Answers {
        Answers {
            zone: Some(z.into()),
            nameservers: ns.iter().map(|s| (*s).to_owned()).collect(),
            ..Answers::default()
        }
    }

    #[test]
    fn hostnames_from_urls() {
        assert_eq!(
            hostname_of("https://floor.example.com"),
            Some("floor.example.com".into())
        );
        assert_eq!(
            hostname_of("https://Floor.Example.com:8443/x?y"),
            Some("floor.example.com".into())
        );
        assert_eq!(hostname_of("http://127.0.0.1:8080"), None);
        assert_eq!(hostname_of("http://localhost:8080"), None);
        assert_eq!(hostname_of("http://[::1]:8080"), None);
    }

    #[test]
    fn providers_from_nameservers() {
        let ns = |n: &str| vec![n.to_owned()];
        assert_eq!(
            provider_name(&ns("lara.ns.cloudflare.com.")),
            Some("Cloudflare")
        );
        assert_eq!(
            provider_name(&ns("ns-1234.awsdns-12.org")),
            Some("Amazon Route 53")
        );
        assert_eq!(
            provider_name(&ns("ns01.domaincontrol.com")),
            Some("GoDaddy")
        );
        assert_eq!(
            provider_name(&ns("dns1.registrar-servers.com")),
            Some("Namecheap")
        );
        assert_eq!(provider_name(&ns("ns1.example.net")), None);
    }

    #[test]
    fn a_subdomain_with_no_records_is_told_to_add_a_cname() {
        let c = judge(
            "sac.example.com",
            &zone("example.com", &["a.ns.cloudflare.com"]),
            &server(),
        );
        assert_eq!(c.state, DomainState::PendingDns);
        assert!(!c.apex);
        assert_eq!(c.provider.as_deref(), Some("Cloudflare"));
        assert_eq!(c.records, vec![rec("CNAME", "sac", "floor.example.com")]);
        assert_eq!(c.alternative, vec![rec("A", "sac", "18.138.97.107")]);
        assert!(c.message.contains("at Cloudflare"), "{}", c.message);
    }

    #[test]
    fn an_apex_gets_a_records() {
        let mut s = server();
        s.v6.push("2001:4860::1".parse().unwrap());
        let c = judge("example.com", &zone("example.com", &[]), &s);
        assert!(c.apex);
        assert_eq!(
            c.records,
            vec![
                rec("A", "@", "18.138.97.107"),
                rec("AAAA", "@", "2001:4860::1")
            ]
        );
        assert!(c.alternative.is_empty());
        assert!(c.message.contains("your DNS provider"));
    }

    #[test]
    fn deep_subdomains_are_named_relative_to_the_zone() {
        let c = judge("a.b.example.co.uk", &zone("example.co.uk", &[]), &server());
        assert_eq!(c.records[0].name, "a.b");
    }

    #[test]
    fn records_pointing_here_are_valid() {
        let mut a = zone("example.com", &[]);
        a.a = vec!["18.138.97.107".parse().unwrap()];
        assert_eq!(
            judge("sac.example.com", &a, &server()).state,
            DomainState::Valid
        );

        let mut c = zone("example.com", &[]);
        c.cname = Some("floor.example.com".into());
        c.a = vec!["18.138.97.107".parse().unwrap()];
        assert_eq!(
            judge("sac.example.com", &c, &server()).state,
            DomainState::Valid
        );
    }

    #[test]
    fn records_pointing_elsewhere_are_named_for_removal() {
        let mut a = zone("example.com", &[]);
        a.a = vec!["203.0.113.9".parse().unwrap()];
        let c = judge("sac.example.com", &a, &server());
        assert_eq!(c.state, DomainState::WrongRecords);
        assert_eq!(c.remove, vec![rec("A", "sac", "203.0.113.9")]);
        assert!(c.message.contains("203.0.113.9"));

        // Through a CNAME, the CNAME is what goes.
        let mut cn = zone("example.com", &[]);
        cn.cname = Some("elsewhere.example.net".into());
        cn.a = vec!["203.0.113.9".parse().unwrap()];
        let c = judge("sac.example.com", &cn, &server());
        assert_eq!(c.remove, vec![rec("CNAME", "sac", "elsewhere.example.net")]);
    }

    #[test]
    fn a_stray_aaaa_is_wrong_even_when_the_a_record_is_right() {
        let mut a = zone("example.com", &[]);
        a.a = vec!["18.138.97.107".parse().unwrap()];
        a.aaaa = vec!["2600:1f18::1".parse().unwrap()];
        let c = judge("sac.example.com", &a, &server());
        assert_eq!(c.state, DomainState::WrongRecords);
        assert_eq!(c.remove, vec![rec("AAAA", "sac", "2600:1f18::1")]);
        assert!(c.message.contains("IPv6"), "{}", c.message);
    }

    #[test]
    fn cloudflare_addresses_mean_proxied() {
        let mut a = zone("example.com", &["a.ns.cloudflare.com"]);
        a.a = vec!["104.21.3.4".parse().unwrap()];
        let c = judge("sac.example.com", &a, &server());
        assert_eq!(c.state, DomainState::Proxied);
        assert!(c.message.contains("DNS only"));
    }

    #[test]
    fn an_unknown_server_address_cant_judge() {
        let s = Server::default();
        let mut a = zone("example.com", &[]);
        a.a = vec!["203.0.113.9".parse().unwrap()];
        let c = judge("sac.example.com", &a, &s);
        assert_eq!(c.state, DomainState::Unknown);
        assert!(c.records.is_empty());
        // With nothing found it is still plainly pending.
        assert_eq!(
            judge("sac.example.com", &zone("example.com", &[]), &s).state,
            DomainState::PendingDns
        );
    }

    #[test]
    fn no_cname_when_floords_hostname_is_proxied_or_is_the_address() {
        let mut s = server();
        s.hostname_direct = false;
        let c = judge("sac.example.com", &zone("example.com", &[]), &s);
        assert_eq!(c.records, vec![rec("A", "sac", "18.138.97.107")]);
        let c = judge("floor.example.com", &zone("example.com", &[]), &server());
        assert_eq!(c.records, vec![rec("A", "floor", "18.138.97.107")]);
    }

    #[test]
    fn only_public_addresses_count() {
        assert!(is_public("18.138.97.107".parse().unwrap()));
        assert!(!is_public("10.0.0.5".parse().unwrap()));
        assert!(!is_public("100.64.1.1".parse().unwrap()));
        assert!(!is_public("fd00::1".parse().unwrap()));
        assert!(is_public("2600:1f18::1".parse().unwrap()));
    }

    #[test]
    fn rechecks_slow_down_after_an_hour() {
        let now = Instant::now();
        let check = judge("sac.example.com", &zone("example.com", &[]), &server());
        let e = Entry {
            check,
            at: now - Duration::from_secs(90),
            pending_since: Some(now - Duration::from_secs(120)),
        };
        assert!(e.due(now));
        let e = Entry {
            pending_since: Some(now - Duration::from_secs(7200)),
            ..e
        };
        assert!(!e.due(now));
    }

    /// Real public DNS: `cargo test -p floor-gateway -- --ignored public_dns`.
    #[tokio::test]
    #[ignore = "needs the internet"]
    async fn public_dns_answers() {
        let r = resolver();
        let apex = lookup(&r, "example.com").await.unwrap();
        assert!(!apex.a.is_empty());
        assert_eq!(apex.zone.as_deref(), Some("example.com"));
        assert!(!apex.nameservers.is_empty());
        let sub = lookup(&r, "www.example.com").await.unwrap();
        assert_eq!(sub.zone.as_deref(), Some("example.com"), "{sub:?}");
        let none = lookup(&r, "no-such-name-floor-test.example.com")
            .await
            .unwrap();
        assert!(none.a.is_empty() && none.cname.is_none());
        eprintln!("{apex:?}\n{sub:?}");
    }
}
