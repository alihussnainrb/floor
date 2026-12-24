//! What Floor itself answers on a project's own hostnames, beside whatever the project deploys
//! there: devices claim, sign in and connect at `gate.example.com`, for the project `gate` only.
//!
//! The gateway sends these requests to floord ahead of the customer's app, and floord looks up
//! whose hostname it is ([`project_at`]) before anything answers. A handler that finds a
//! [`ProjectAddress`] in the request's extensions serves that project and no other.

use axum::http::{HeaderMap, Method, header};
use sqlx::PgPool;
use uuid::Uuid;

use crate::Result;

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
}

/// The paths Floor answers on a project's hostnames, each exactly as written. The one list: the
/// gateway, floord and deploys all go by it.
pub const FLOORS: &[(&str, Asks)] = &[
    (DEVICE_CLAIM, Asks::Post),
    (DEVICE_TOKEN, Asks::Post),
    (CONNECT_AGENT, Asks::WebSocket),
    (MQTT, Asks::WebSocket),
];

/// Whether Floor itself answers this request on a project's hostname.
pub fn is_floors(method: &Method, path: &str, headers: &HeaderMap) -> bool {
    FLOORS.iter().any(|(p, asks)| {
        *p == path
            && match asks {
                Asks::Post => method == Method::POST,
                Asks::WebSocket => headers
                    .get(header::UPGRADE)
                    .and_then(|v| v.to_str().ok())
                    .is_some_and(|v| v.eq_ignore_ascii_case("websocket")),
            }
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
