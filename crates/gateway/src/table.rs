//! The routes floord serves, in memory: hostname → routes, longest path prefix first.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use floor::api::RouteKind;
use floor_core::addresses::Floors;
use http::Uri;
use uuid::Uuid;

#[derive(Debug)]
pub(crate) struct Route {
    pub id: Uuid,
    pub hostname: String,
    pub path_prefix: String,
    pub project: Option<String>,
    pub kind: RouteKind,
    pub upstreams: Vec<Upstream>,
    pub redirect_to: Option<String>,
    pub strip_prefix: bool,
    pub rate_limit: Option<u32>,
    /// Round-robin position among `upstreams`.
    next: AtomicUsize,
}

/// A base URL requests are passed to: scheme, authority and an optional base path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Upstream {
    /// As configured, e.g. `http://10.0.0.5:3000`; the key for health.
    pub url: String,
    pub scheme: String,
    pub authority: String,
    /// Without a trailing slash; empty for none.
    pub base_path: String,
    socket_addr: String,
}

impl Upstream {
    pub fn parse(url: &str) -> Result<Self, String> {
        let uri: Uri = url
            .parse()
            .map_err(|_| format!("{url:?} is not a URL like http://10.0.0.5:3000"))?;
        let scheme = match uri.scheme_str() {
            Some(s @ ("http" | "https")) => s.to_owned(),
            _ => return Err(format!("{url:?} must start with http:// or https://")),
        };
        let authority = uri
            .authority()
            .filter(|a| !a.host().is_empty())
            .ok_or_else(|| format!("{url:?} has no host"))?;
        if authority.as_str().contains('@') {
            return Err(format!("{url:?} must not contain credentials"));
        }
        if uri.query().is_some() {
            return Err(format!("{url:?} must not have a query"));
        }
        let port = authority
            .port_u16()
            .unwrap_or(if scheme == "https" { 443 } else { 80 });
        Ok(Self {
            url: url.to_owned(),
            socket_addr: format!("{}:{port}", authority.host()),
            scheme,
            authority: authority.as_str().to_owned(),
            base_path: uri.path().trim_end_matches('/').to_owned(),
        })
    }

    /// `host:port` to check and connect to.
    pub fn socket_addr(&self) -> String {
        self.socket_addr.clone()
    }
}

impl Route {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: Uuid,
        hostname: String,
        path_prefix: String,
        project: Option<String>,
        kind: RouteKind,
        upstreams: Vec<Upstream>,
        redirect_to: Option<String>,
        strip_prefix: bool,
        rate_limit: Option<u32>,
    ) -> Self {
        Self {
            id,
            hostname,
            path_prefix,
            project,
            kind,
            upstreams,
            redirect_to,
            strip_prefix,
            rate_limit,
            next: AtomicUsize::new(0),
        }
    }

    /// Does `path` fall under this route's prefix? `/api` covers `/api` and `/api/x`, not `/apix`.
    pub fn covers(&self, path: &str) -> bool {
        prefix_covers(&self.path_prefix, path)
    }

    /// The path passed on: without the prefix when `strip_prefix` is set.
    pub fn forwarded_path<'a>(&self, path: &'a str) -> std::borrow::Cow<'a, str> {
        if !self.strip_prefix || self.path_prefix == "/" {
            return path.into();
        }
        let rest = &path[self.path_prefix.len().min(path.len())..];
        if rest.is_empty() {
            "/".into()
        } else if rest.starts_with('/') {
            rest.into()
        } else {
            format!("/{rest}").into()
        }
    }

    /// The next upstream in turn, skipping ones `healthy` says are down (unless all are).
    pub fn pick(&self, healthy: impl Fn(&str) -> bool) -> Option<&Upstream> {
        let n = self.upstreams.len();
        if n == 0 {
            return None;
        }
        let start = self.next.fetch_add(1, Ordering::Relaxed);
        (0..n)
            .map(|i| &self.upstreams[(start + i) % n])
            .find(|u| healthy(&u.url))
            .or(Some(&self.upstreams[start % n]))
    }
}

pub(crate) fn prefix_covers(prefix: &str, path: &str) -> bool {
    prefix == "/"
        || path == prefix
        || (path.starts_with(prefix)
            && (prefix.ends_with('/') || path.as_bytes().get(prefix.len()) == Some(&b'/')))
}

/// The hostname of a project whose devices or users talk to Floor there.
#[derive(Debug)]
pub(crate) struct Address {
    /// To floord. Not one in `gateway.routes`: its id is nil.
    pub route: Arc<Route>,
    /// On Floor's own domain (`sl.floor.example`), not one of the customer's.
    pub on_floors: bool,
}

#[derive(Debug, Default)]
pub(crate) struct RouteTable {
    hosts: HashMap<String, Vec<Arc<Route>>>,
    addresses: HashMap<String, Address>,
}

impl RouteTable {
    pub fn new(routes: Vec<Route>) -> Self {
        let mut hosts: HashMap<String, Vec<Arc<Route>>> = HashMap::new();
        for r in routes {
            hosts
                .entry(r.hostname.clone())
                .or_default()
                .push(Arc::new(r));
        }
        for list in hosts.values_mut() {
            list.sort_by_key(|r| std::cmp::Reverse(r.path_prefix.len()));
        }
        Self {
            hosts,
            addresses: HashMap::new(),
        }
    }

    /// With the hostnames devices and projects' users call Floor at: (hostname, project, whether
    /// it's on Floor's domain).
    pub fn with_addresses(mut self, list: Vec<(String, String, bool)>) -> Self {
        self.addresses = list
            .into_iter()
            .map(|(hostname, project, on_floors)| {
                let route = Arc::new(Route::new(
                    Uuid::nil(),
                    hostname.clone(),
                    "/".into(),
                    Some(project),
                    RouteKind::Floor,
                    vec![],
                    None,
                    false,
                    None,
                ));
                (hostname, Address { route, on_floors })
            })
            .collect();
        self
    }

    pub fn address(&self, host: &str) -> Option<&Address> {
        self.addresses.get(host)
    }

    /// Where a request goes that `floors` says is one Floor itself answers on a project's
    /// hostname, or any other. On a customer's own hostname an app of theirs that covers the
    /// path keeps it: it may well sign its devices in itself, and did before Floor could. So does
    /// an app on any hostname when the path names another project.
    pub fn route_for(
        &self,
        host: &str,
        path: &str,
        floors: Option<Floors<'_>>,
    ) -> Option<Arc<Route>> {
        let found = self.find(host, path);
        if let Some(floors) = floors
            && let Some(a) = self.addresses.get(host)
            && a.route.project.as_deref().is_some_and(|p| floors.is_for(p))
        {
            let theirs = found.as_ref().is_some_and(|r| {
                matches!(
                    r.kind,
                    RouteKind::Upstream | RouteKind::Functions | RouteKind::Redirect
                )
            });
            if a.on_floors || !theirs {
                return Some(a.route.clone());
            }
        }
        found
    }

    pub fn find(&self, host: &str, path: &str) -> Option<Arc<Route>> {
        self.hosts
            .get(host)?
            .iter()
            .find(|r| r.covers(path))
            .cloned()
    }

    pub fn is_mqtt_host(&self, host: &str) -> bool {
        self.hosts
            .get(host)
            .is_some_and(|l| l.iter().any(|r| r.kind == RouteKind::Mqtt))
    }

    pub fn hostnames(&self) -> Vec<String> {
        let mut out: Vec<String> = self.hosts.keys().cloned().collect();
        out.extend(
            self.addresses
                .keys()
                .filter(|h| !self.hosts.contains_key(*h))
                .cloned(),
        );
        out
    }

    pub fn routes(&self) -> impl Iterator<Item = &Arc<Route>> {
        self.hosts.values().flatten()
    }
}

/// The hostname a request is for, lowercased, without port or trailing dot.
pub(crate) fn request_host(uri: &Uri, host_header: Option<&str>) -> Option<String> {
    let raw = uri.host().or(host_header)?;
    let host = if raw.starts_with('[') {
        raw.split_inclusive(']').next().unwrap_or(raw)
    } else {
        raw.split(':').next().unwrap_or(raw)
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    (!host.is_empty()).then_some(host)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route(prefix: &str, strip: bool) -> Route {
        Route::new(
            Uuid::nil(),
            "a.example.com".into(),
            prefix.into(),
            None,
            RouteKind::Upstream,
            vec![
                Upstream::parse("http://10.0.0.1:3000").unwrap(),
                Upstream::parse("http://10.0.0.2:3000").unwrap(),
            ],
            None,
            strip,
            None,
        )
    }

    #[test]
    fn prefixes_match_on_segments() {
        assert!(prefix_covers("/", "/anything"));
        assert!(prefix_covers("/api", "/api"));
        assert!(prefix_covers("/api", "/api/v1"));
        assert!(!prefix_covers("/api", "/apix"));
        assert!(prefix_covers("/api/", "/api/v1"));
        assert!(!prefix_covers("/api/", "/api"));
    }

    #[test]
    fn longest_prefix_wins() {
        let table = RouteTable::new(vec![route("/", false), route("/api", false)]);
        assert_eq!(
            table.find("a.example.com", "/api/x").unwrap().path_prefix,
            "/api"
        );
        assert_eq!(
            table.find("a.example.com", "/apix").unwrap().path_prefix,
            "/"
        );
        assert!(table.find("b.example.com", "/").is_none());
    }

    #[test]
    fn floors_paths_on_a_projects_address() {
        let addresses = |on_floors| vec![("a.example.com".into(), "sl".into(), on_floors)];
        let app = || vec![route("/", false)];
        let kind = |t: &RouteTable, floors: bool| {
            let floors = floors.then_some(Floors { names: None });
            t.route_for("a.example.com", "/mqtt", floors)
        };
        // On Floor's domain Floor answers its own paths, whatever is deployed there.
        let t = RouteTable::new(app()).with_addresses(addresses(true));
        assert_eq!(kind(&t, true).unwrap().kind, RouteKind::Floor);
        assert_eq!(kind(&t, false).unwrap().kind, RouteKind::Upstream);
        // On a customer's own hostname their app comes first.
        let t = RouteTable::new(app()).with_addresses(addresses(false));
        assert_eq!(kind(&t, true).unwrap().kind, RouteKind::Upstream);
        // Functions are their app too.
        let functions = Route::new(
            Uuid::now_v7(),
            "a.example.com".into(),
            "/".into(),
            Some("sl".into()),
            RouteKind::Functions,
            vec![],
            None,
            false,
            None,
        );
        let t = RouteTable::new(vec![functions]).with_addresses(addresses(false));
        assert_eq!(kind(&t, true).unwrap().kind, RouteKind::Functions);
        // With nothing deployed only Floor's paths answer, and it still needs a certificate.
        let t = RouteTable::new(vec![]).with_addresses(addresses(false));
        assert_eq!(kind(&t, true).unwrap().project.as_deref(), Some("sl"));
        assert!(kind(&t, false).is_none());
        assert_eq!(t.hostnames(), ["a.example.com"]);
        let mqtt = Some(Floors { names: None });
        assert!(t.route_for("b.example.com", "/mqtt", mqtt).is_none());
        // Another project's sign-in isn't Floor's to answer here.
        let t = RouteTable::new(app()).with_addresses(addresses(true));
        let auth = |names| {
            let floors = Some(Floors { names: Some(names) });
            let found = t.route_for("a.example.com", &format!("/auth/v1/{names}/token"), floors);
            found.unwrap().kind
        };
        assert_eq!(auth("sl"), RouteKind::Floor);
        assert_eq!(auth("wt"), RouteKind::Upstream);
    }

    #[test]
    fn strip_prefix() {
        let r = route("/api", true);
        assert_eq!(r.forwarded_path("/api"), "/");
        assert_eq!(r.forwarded_path("/api/v1"), "/v1");
        assert_eq!(route("/api", false).forwarded_path("/api/v1"), "/api/v1");
    }

    #[test]
    fn round_robin_skips_unhealthy() {
        let r = route("/", false);
        let picks: Vec<_> = (0..4)
            .map(|_| r.pick(|_| true).unwrap().url.clone())
            .collect();
        assert_eq!(picks[0], picks[2]);
        assert_ne!(picks[0], picks[1]);
        for _ in 0..4 {
            assert_eq!(
                r.pick(|u| u.contains("10.0.0.2")).unwrap().url,
                "http://10.0.0.2:3000"
            );
        }
        // All down: still try one rather than fail outright.
        assert!(r.pick(|_| false).is_some());
    }

    #[test]
    fn upstreams_parse() {
        let u = Upstream::parse("https://old.example.com/app/").unwrap();
        assert_eq!(u.authority, "old.example.com");
        assert_eq!(u.base_path, "/app");
        assert_eq!(u.socket_addr(), "old.example.com:443");
        assert_eq!(
            Upstream::parse("http://10.0.0.5:3000")
                .unwrap()
                .socket_addr(),
            "10.0.0.5:3000"
        );
        assert_eq!(
            Upstream::parse("http://[::1]:3000").unwrap().socket_addr(),
            "[::1]:3000"
        );
        assert_eq!(
            Upstream::parse("http://[::1]").unwrap().socket_addr(),
            "[::1]:80"
        );
        assert!(Upstream::parse("ftp://x").is_err());
        assert!(Upstream::parse("http://u:p@x").is_err());
        assert!(Upstream::parse("10.0.0.5:3000").is_err());
    }

    #[test]
    fn hosts_from_requests() {
        let uri: Uri = "/x".parse().unwrap();
        assert_eq!(
            request_host(&uri, Some("A.Example.com:8443")).unwrap(),
            "a.example.com"
        );
        assert_eq!(
            request_host(&uri, Some("a.example.com.")).unwrap(),
            "a.example.com"
        );
        let abs: Uri = "https://b.example.com/x".parse().unwrap();
        assert_eq!(request_host(&abs, None).unwrap(), "b.example.com");
        assert!(request_host(&uri, None).is_none());
    }
}
