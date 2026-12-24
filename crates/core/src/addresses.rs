//! What Floor itself answers on a project's own hostnames, beside whatever the project deploys
//! there: devices claim, sign in and connect at `gate.example.com`, and the project's users sign
//! in and follow live updates there, for the project `gate` only.
//!
//! The gateway sends these requests to floord ahead of the customer's app, and floord looks up
//! whose hostname it is ([`project_at`]) before anything answers. A handler that finds a
//! [`ProjectAddress`] in the request's extensions serves that project and no other.

use axum::http::{HeaderMap, Method, header};
use sqlx::PgPool;
use uuid::Uuid;

use crate::{Error, ProjectsDomain, Result, projects};

pub const DEVICE_CLAIM: &str = "/v1/devices/claim";
pub const DEVICE_TOKEN: &str = "/v1/devices/token";
pub const CONNECT_AGENT: &str = "/v1/connect/agent";
pub const MQTT: &str = "/mqtt";

/// What kind of request a path is Floor's for. Any other request there is the project's: its
/// site can still have a page at `/mqtt`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asks {
    Post,
    WebSocket,
    /// Whatever the method. Only for paths that name the project.
    Any,
    /// As `Any`, and every path below it.
    AnyUnder,
}

/// Stands for the project's slug in [`FLOORS`].
const PROJECT: &str = "{project}";

/// The paths Floor answers on a project's hostnames, each exactly as written, with the project's
/// own slug for `{project}`. The one list: the gateway, floord and deploys all go by it.
const FLOORS: &[(&str, Asks)] = &[
    (DEVICE_CLAIM, Asks::Post),
    (DEVICE_TOKEN, Asks::Post),
    (CONNECT_AGENT, Asks::WebSocket),
    (MQTT, Asks::WebSocket),
    ("/auth/v1/{project}", Asks::AnyUnder),
    ("/v1/projects/{project}/realtime/sse", Asks::Any),
    ("/v1/projects/{project}/realtime/ws", Asks::Any),
    ("/v1/projects/{project}/realtime/publish", Asks::Any),
];

/// What Floor answers on the hostnames of `project`: each path, and the requests that are Floor's.
pub fn floors_of(project: &str) -> impl Iterator<Item = (String, Asks)> {
    FLOORS
        .iter()
        .map(move |(path, asks)| (path.replace(PROJECT, project), *asks))
}

/// A request for something Floor answers on the hostnames of the project it's for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Floors<'a> {
    /// The project the path names, as it's written there. None for devices' paths: those are for
    /// the project whose hostname it is.
    pub names: Option<&'a str>,
}

impl Floors<'_> {
    /// Whether it's Floor's on a hostname of `project`.
    pub fn is_for(&self, project: &str) -> bool {
        self.names.is_none_or(|named| named == project)
    }
}

/// Whether this request is for something Floor itself answers on a project's hostname.
pub fn floors<'a>(method: &Method, path: &'a str, headers: &HeaderMap) -> Option<Floors<'a>> {
    FLOORS.iter().find_map(|(pattern, asks)| {
        let names = match pattern.split_once(PROJECT) {
            None => (*pattern == path).then_some(None)?,
            Some((before, after)) => {
                let rest = path.strip_prefix(before)?;
                let (named, rest) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
                let below = rest.strip_prefix(after)?;
                (below.is_empty() || (*asks == Asks::AnyUnder && below.starts_with('/')))
                    .then_some(Some(named))?
            }
        };
        let asked = match asks {
            Asks::Post => method == Method::POST,
            Asks::WebSocket => headers
                .get(header::UPGRADE)
                .and_then(|v| v.to_str().ok())
                .is_some_and(|v| v.eq_ignore_ascii_case("websocket")),
            Asks::Any | Asks::AnyUnder => true,
        };
        asked.then_some(Floors { names })
    })
}

/// A hostname that belongs to a project: its address on Floor's domain, or one of the
/// customer's own.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct ProjectAddress {
    pub hostname: String,
    pub project: String,
    pub project_id: Uuid,
}

impl ProjectAddress {
    /// Whether `url` is `path` at this address. The scheme and port may be any: development has
    /// `http://gate.localhost:8080`.
    pub fn is_url(&self, url: &str, path: &str) -> bool {
        let Ok(uri) = url.parse::<axum::http::Uri>() else {
            return false;
        };
        matches!(uri.scheme_str(), Some("https" | "http"))
            && uri.authority().is_some_and(|a| !a.as_str().contains('@'))
            && uri
                .host()
                .is_some_and(|h| h.eq_ignore_ascii_case(&self.hostname))
            && uri.path() == path
            && uri.query().is_none()
    }
}

/// Whose hostname this is, if a project's.
pub async fn project_at(db: &PgPool, hostname: &str) -> Result<Option<ProjectAddress>> {
    Ok(sqlx::query_as(
        "SELECT h.hostname, p.slug AS project, p.id AS project_id
           FROM core.project_hostnames h JOIN core.projects p ON p.id = h.project_id
          WHERE h.hostname = $1",
    )
    .bind(hostname)
    .fetch_optional(db)
    .await?)
}

/// Give each project that Floor answers for at its own hostnames (`core.addressed_projects`) its
/// address on Floor's domain, unless it has it, and note that Floor gave it: one made before
/// Floor had a domain, that never deployed, say. Others get theirs when they're made, or on their
/// next deploy. Returns the ones given or noted now.
pub async fn give(db: &PgPool, domain: &ProjectsDomain) -> Result<Vec<String>> {
    let without: Vec<String> = sqlx::query_scalar(
        "SELECT v.slug FROM core.addressed_projects v
          WHERE NOT EXISTS (SELECT 1 FROM core.project_hostnames h
                             WHERE h.project_id = v.id AND h.hostname = v.slug || '.' || $1
                               AND h.from_floor)
          ORDER BY v.slug",
    )
    .bind(domain.as_str())
    .fetch_all(db)
    .await?;
    let mut given = Vec::new();
    for slug in without {
        // A name that's Floor's own (`app`), or an address someone else has: that project's
        // devices and users go on using Floor's address.
        if domain.check_slug(&slug).is_err() {
            continue;
        }
        let claimed = match projects::get(db, &slug).await {
            Ok(p) => projects::claim_address(db, &p, domain).await,
            Err(e) => Err(e),
        };
        match claimed {
            Ok(address) => given.push(address),
            Err(e @ Error::Internal(_)) => return Err(e),
            Err(e) => tracing::debug!(project = %slug, error = %e, "no address for it"),
        }
    }
    Ok(given)
}

/// The host a request is for, lowercase and without its port.
pub fn host_of(headers: &HeaderMap) -> Option<String> {
    let raw = headers
        .get("x-forwarded-host")
        .or_else(|| headers.get(header::HOST))?
        .to_str()
        .ok()?;
    let host = raw.split(',').next()?.trim();
    // Drop a port, but keep IPv6 literals whole.
    let host = match host.rsplit_once(':') {
        Some((h, p)) if !h.contains(':') && p.chars().all(|c| c.is_ascii_digit()) => h,
        _ => host,
    };
    Some(host.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floors_paths_are_exact() {
        let is_floors = |method: &Method, path: &str, headers: &HeaderMap| {
            floors(method, path, headers).is_some_and(|f| f.is_for("gate"))
        };
        let none = HeaderMap::new();
        let mut ws = HeaderMap::new();
        ws.insert(header::UPGRADE, "WebSocket".parse().unwrap());
        assert!(is_floors(&Method::POST, "/v1/devices/token", &none));
        assert!(is_floors(&Method::GET, "/mqtt", &ws));
        // The project's own page at the same path, its app's other paths, and the rest of
        // Floor's API.
        assert!(!is_floors(&Method::GET, "/mqtt", &none));
        assert!(!is_floors(&Method::GET, "/v1/devices/token", &none));
        assert!(!is_floors(&Method::POST, "/v1/devices/token/", &none));
        assert!(!is_floors(&Method::POST, "/v1/devices", &none));
        assert!(!is_floors(&Method::GET, "/mqtt/x", &ws));
    }

    #[test]
    fn paths_that_name_a_project_are_its_own() {
        let ask = |path| floors(&Method::OPTIONS, path, &HeaderMap::new());
        for own in [
            "/auth/v1/gate",
            "/auth/v1/gate/token",
            "/auth/v1/gate/.well-known/jwks.json",
            "/v1/projects/gate/realtime/sse",
            "/v1/projects/gate/realtime/ws",
            "/v1/projects/gate/realtime/publish",
        ] {
            let f = ask(own).unwrap();
            assert!(f.is_for("gate") && !f.is_for("lamp"), "{own}");
        }
        // Named some other way it's nobody's here, not `gate`'s.
        for odd in ["/auth/v1/g%61te/token", "/auth/v1/", "/auth/v1//gate/token"] {
            assert!(!ask(odd).unwrap().is_for("gate"), "{odd}");
        }
        // The rest of Floor's API, and the app's own paths.
        for not in [
            "/auth/v1",
            "/auth/v2/gate/token",
            "/authors/v1/gate",
            "/x/auth/v1/gate/token",
            "/v1/projects/gate",
            "/v1/projects/gate/realtime",
            "/v1/projects/gate/realtime/settings",
            "/v1/projects/gate/realtime/sse/x",
            "/v1/projects/gate/x/realtime/sse",
            "/v1/projects/gate/devices",
        ] {
            assert_eq!(ask(not), None, "{not}");
        }
    }

    #[test]
    fn a_url_at_the_address() {
        let a = ProjectAddress {
            hostname: "gate.example.com".into(),
            project: "gate".into(),
            project_id: Uuid::nil(),
        };
        for yes in [
            "https://gate.example.com/v1/devices/token",
            "https://Gate.example.com:8443/v1/devices/token",
            "http://gate.example.com/v1/devices/token",
        ] {
            assert!(a.is_url(yes, DEVICE_TOKEN), "{yes}");
        }
        for no in [
            "https://lamp.example.com/v1/devices/token",
            "https://gate.example.com.evil.dev/v1/devices/token",
            "https://gate.example.com@evil.dev/v1/devices/token",
            "https://x@gate.example.com/v1/devices/token",
            "https://gate.example.com/v1/devices/token?x",
            "https://gate.example.com/v1/devices/claim",
            "gate.example.com/v1/devices/token",
            "",
        ] {
            assert!(!a.is_url(no, DEVICE_TOKEN), "{no}");
        }
    }
}
