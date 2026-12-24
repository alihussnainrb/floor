//! Point a hostname at the deployment that serves it: a gateway route per environment (and per
//! pull request), which deploys creates, changes and removes itself. Preview hostnames are added
//! to the project's hostnames while the preview exists.

use std::sync::Arc;

use floor::api::{CreateRoute, RouteKind};
use floor_core::{Error, Result};
use floor_engine::functions::Version;
use uuid::Uuid;

use crate::{DeploysState, functions, sites};

/// The note on routes deploys manages; routes without it are an operator's, never touched.
pub const NOTE_PREFIX: &str = "Deploys: ";

/// Where a preview of `target` for pull request `pr` lives: one label under the preview domain
/// (`dash-sl-pr-12.preview.example.com`), so one wildcard certificate and DNS record cover all.
pub fn preview_hostname(s: &DeploysState, project: &str, target: &str, pr: i32) -> Result<String> {
    let domain =
        s.config.preview_domain.as_deref().ok_or_else(|| {
            Error::conflict("previews are off: floord has no deploys.preview_domain")
        })?;
    let label = format!("{target}-{project}-pr-{pr}");
    if label.len() > 63 {
        return Err(Error::invalid(format!(
            "{label} is too long for a hostname label (63); shorten the target's name"
        )));
    }
    Ok(format!("{label}.{domain}"))
}

/// A target's address: `sac.example.com`, or `sac.example.com/api` for an app mounted under a
/// path (one hostname for a dashboard and its API, no CORS). Returns the hostname and the
/// gateway route's path prefix (`/`, or `/api`).
pub fn split_mount(address: &str) -> Result<(&str, String)> {
    let Some((host, path)) = address.split_once('/') else {
        return Ok((address, "/".into()));
    };
    let path = path.trim_end_matches('/');
    let ok = !path.is_empty()
        && path.len() <= 100
        && path.split('/').all(|seg| {
            !seg.is_empty()
                && seg != "."
                && seg != ".."
                && seg.chars().all(|c| {
                    c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_' | '.')
                })
        });
    if !ok {
        return Err(Error::invalid(format!(
            "{address:?}: a mount is a hostname and a path, like sac.example.com/api"
        )));
    }
    Ok((host, format!("/{path}")))
}

pub struct Serve<'a> {
    pub project: &'a str,
    pub project_id: Uuid,
    pub target_id: Uuid,
    pub target: &'a str,
    pub to: To<'a>,
    pub environment: &'a str,
    pub pr: i32,
    pub deployment: Uuid,
    /// `host` or `host/path` (see [`split_mount`]).
    pub hostname: &'a str,
}

/// What answers a target's requests.
pub enum To<'a> {
    /// floord itself, with the site's files.
    Site,
    /// The app, at this address.
    App(String),
    Functions(&'a Arc<Version>),
}

/// Route `hostname` to this deployment, replacing whatever deployment served it; the route's id.
pub async fn serve(s: &DeploysState, v: Serve<'_>) -> Result<Uuid> {
    if v.environment == "preview" {
        // The project owns its preview hostnames while they exist.
        let owner: Option<Uuid> = sqlx::query_scalar(
            "INSERT INTO core.project_hostnames (hostname, project_id) VALUES ($1, $2)
             ON CONFLICT (hostname) DO UPDATE SET hostname = EXCLUDED.hostname
             RETURNING project_id",
        )
        .bind(v.hostname)
        .bind(v.project_id)
        .fetch_optional(&s.db)
        .await?;
        if owner != Some(v.project_id) {
            return Err(Error::conflict(format!(
                "{} belongs to another project",
                v.hostname
            )));
        }
    }
    let note = format!("{NOTE_PREFIX}{} {}", v.target, v.environment);
    // What this target's environment serves now: when its hostname changed, the old route
    // (and a preview's old hostname) go, rather than staying orphaned.
    let current: Option<(Option<Uuid>, String)> = sqlx::query_as(
        "SELECT route_id, hostname FROM deploys.active
          WHERE target_id = $1 AND environment = $2 AND pr = $3",
    )
    .bind(v.target_id)
    .bind(v.environment)
    .bind(v.pr)
    .fetch_optional(&s.db)
    .await?;
    // The old route goes only once the new one serves (below): if the new hostname turns out
    // to be taken, production keeps serving where it was.
    let (kind, upstreams) = match &v.to {
        To::Site => (RouteKind::Floor, Vec::new()),
        To::App(upstream) => (RouteKind::Upstream, vec![upstream.clone()]),
        To::Functions(_) => (RouteKind::Functions, Vec::new()),
    };
    let (host, prefix) = split_mount(v.hostname)?;
    let existing = floor_gateway::routes::list(&s.gateway, Some(v.project))
        .await?
        .into_iter()
        .find(|r| r.hostname == host && r.path_prefix == prefix);
    let route_id = match existing {
        Some(r) if !r.note.starts_with(NOTE_PREFIX) => {
            return Err(Error::conflict(format!(
                "{} already has a gateway route that deploys doesn't manage; remove it first",
                v.hostname
            )));
        }
        // Another target's route: two targets can't share a hostname, and unserving one mustn't
        // take the other's route with it.
        Some(r) if r.note != note => {
            return Err(Error::conflict(format!(
                "{} is already served by {}; give this target another hostname",
                v.hostname,
                r.note.trim_start_matches(NOTE_PREFIX)
            )));
        }
        // Also when an app has become functions, or the other way around.
        Some(r) => {
            if let To::Functions(version) = &v.to {
                s.functions()?.serve(r.id, version);
            }
            floor_gateway::routes::go_to(&s.gateway, r.id, kind, &upstreams).await?;
            r.id
        }
        None => {
            let id = Uuid::now_v7();
            if let To::Functions(version) = &v.to {
                s.functions()?.serve(id, version);
            }
            floor_gateway::routes::create_as(
                &s.gateway,
                id,
                CreateRoute {
                    hostname: host.to_owned(),
                    // The app sees the whole path (`/api/visits`), as its routes name it.
                    path_prefix: prefix.clone(),
                    project: Some(v.project.to_owned()),
                    kind,
                    upstreams,
                    redirect_to: None,
                    strip_prefix: false,
                    rate_limit: None,
                    note,
                },
            )
            .await?
            .id
        }
    };
    sqlx::query(
        "INSERT INTO deploys.active (target_id, environment, pr, deployment_id, route_id, hostname)
         VALUES ($1, $2, $3, $4, $5, $6)
         ON CONFLICT (target_id, environment, pr) DO UPDATE
            SET deployment_id = $4, route_id = $5, hostname = $6, since = now()",
    )
    .bind(v.target_id)
    .bind(v.environment)
    .bind(v.pr)
    .bind(v.deployment)
    .bind(route_id)
    .bind(v.hostname)
    .execute(&s.db)
    .await?;
    if let Some((old_route, old_host)) = &current
        && !old_host.is_empty()
        && old_host != v.hostname
    {
        if let Some(id) = old_route
            && *id != route_id
        {
            match floor_gateway::routes::delete(&s.gateway, *id).await {
                Ok(()) | Err(Error::NotFound(_)) => {}
                Err(e) => return Err(e),
            }
        }
        if v.environment == "preview" {
            sqlx::query("DELETE FROM core.project_hostnames WHERE hostname = $1")
                .bind(old_host)
                .execute(&s.db)
                .await?;
        }
    }
    sites::reload(s).await?;
    Ok(route_id)
}

/// Stop serving a target's environment: its route goes, and a preview's hostname too.
pub async fn unserve(s: &DeploysState, target_id: Uuid, environment: &str, pr: i32) -> Result<()> {
    let row: Option<(Uuid, Option<Uuid>, String)> = sqlx::query_as(
        "DELETE FROM deploys.active WHERE target_id = $1 AND environment = $2 AND pr = $3
         RETURNING deployment_id, route_id, hostname",
    )
    .bind(target_id)
    .bind(environment)
    .bind(pr)
    .fetch_optional(&s.db)
    .await?;
    let Some((deployment, route_id, hostname)) = row else {
        return Ok(());
    };
    functions::gone(s, deployment);
    if let Some(id) = route_id {
        match floor_gateway::routes::delete(&s.gateway, id).await {
            Ok(()) | Err(Error::NotFound(_)) => {}
            Err(e) => return Err(e),
        }
    }
    if environment == "preview" {
        sqlx::query("DELETE FROM core.project_hostnames WHERE hostname = $1")
            .bind(&hostname)
            .execute(&s.db)
            .await?;
    }
    sites::reload(s).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mounts() {
        assert_eq!(
            split_mount("sac.example.com").unwrap(),
            ("sac.example.com", "/".into())
        );
        assert_eq!(
            split_mount("sac.example.com/api/").unwrap(),
            ("sac.example.com", "/api".into())
        );
        assert_eq!(
            split_mount("sac.example.com/v1/edge").unwrap().1,
            "/v1/edge"
        );
        for bad in [
            "sac.example.com/",
            "sac.example.com/../x",
            "sac.example.com/A",
            "h/a b",
        ] {
            assert!(split_mount(bad).is_err(), "{bad}");
        }
    }
}
