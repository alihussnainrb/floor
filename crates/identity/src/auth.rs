//! Who is calling the admin API. These bearer tokens are accepted:
//! - the bootstrap admin token from floord's config (break-glass, CLI in CI),
//! - super users' admin panel sessions (`fsu_…`) and tokens (`fsa_…`), as
//!   [`Principal::Operator`] (see [`crate::superusers`]),
//! - customers' console sessions (`fls_…`) and access tokens (`flp_…`), as [`Principal::Member`],
//!   and
//! - on project routes only, service tokens a product's backend gets with `client_credentials`,
//!   which reach only that project, and (on realtime routes) the access tokens of a project's
//!   signed-in users.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};

use axum::extract::{Path, Request, State};
use axum::http::header::AUTHORIZATION;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use floor_core::Error;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use uuid::Uuid;

use crate::access_tokens;
pub use crate::access_tokens::Area;
use crate::{IdentityState, keys, sessions, superusers, tokens};

/// The bootstrap admin token. Operators can turn it off once people sign in with accounts;
/// while off it matches nothing.
#[derive(Clone)]
pub struct AdminToken {
    digest: Arc<[u8; 32]>,
    enabled: Arc<AtomicBool>,
    /// Unix seconds of the last request it authenticated (0: not since floord started).
    last_used: Arc<AtomicI64>,
}

impl AdminToken {
    pub fn new(token: &str) -> Self {
        Self {
            digest: Arc::new(digest(token)),
            enabled: Arc::new(AtomicBool::new(true)),
            last_used: Arc::new(AtomicI64::new(0)),
        }
    }

    pub fn matches(&self, presented: &str) -> bool {
        // Compare fixed-length digests so neither length nor content leaks through timing.
        let same: bool = digest(presented).ct_eq(self.digest.as_ref()).into();
        if same && self.enabled() {
            self.last_used.store(
                time::OffsetDateTime::now_utc().unix_timestamp(),
                Ordering::Relaxed,
            );
            return true;
        }
        false
    }

    /// Whether the presented token is the admin token, on or off (to say why it's refused).
    pub fn is_admin_token(&self, presented: &str) -> bool {
        digest(presented).ct_eq(self.digest.as_ref()).into()
    }

    pub fn enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    pub fn set_enabled(&self, on: bool) {
        self.enabled.store(on, Ordering::Relaxed);
    }

    pub fn last_used(&self) -> Option<time::OffsetDateTime> {
        match self.last_used.load(Ordering::Relaxed) {
            0 => None,
            t => time::OffsetDateTime::from_unix_timestamp(t).ok(),
        }
    }
}

fn digest(s: &str) -> [u8; 32] {
    Sha256::digest(s.as_bytes()).into()
}

/// The authenticated caller, available to handlers as `Extension<Principal>`.
#[derive(Debug, Clone)]
pub enum Principal {
    AdminToken,
    /// A super user (`identity.superusers`), signed in to the admin panel or with one of their
    /// tokens. `user_id` is the super user's id.
    Operator {
        user_id: Uuid,
        email: String,
        session_id: Uuid,
        /// Signed in with an access token (`session_id` is the token's id), not a session.
        via_token: bool,
    },
    /// A customer signed in to the console: only their team's projects, and the few routes
    /// outside one project that [`member_path`] lists.
    Member {
        user_id: Uuid,
        email: String,
        session_id: Uuid,
        /// Their team; none until onboarding makes it.
        org_id: Option<Uuid>,
        /// Signed in with an access token (`session_id` is the token's id), not a session.
        via_token: bool,
    },
    /// A project's service client, on project routes only.
    Service {
        client_id: String,
        project: String,
    },
    /// A signed-in user of a product (an OIDC access token), on realtime routes only.
    User {
        user_id: Uuid,
        project: String,
    },
    /// CI deploying a linked repository (a GitHub Actions run), on deploy routes only.
    Deploy {
        project: String,
        repository: String,
        /// `production` or `preview`: what this run may deploy.
        environment: String,
        /// The pull request a preview run belongs to: it may touch only that PR's previews.
        pr: Option<i32>,
    },
}

impl Principal {
    /// How this caller appears in activity logs ("granted by …").
    pub fn actor(&self) -> String {
        match self {
            Self::AdminToken => "admin token".into(),
            Self::Operator {
                email,
                via_token,
                session_id,
                ..
            } => {
                if *via_token {
                    format!(
                        "superuser:{email} (token {})",
                        &session_id.simple().to_string()[..8]
                    )
                } else {
                    format!("superuser:{email}")
                }
            }
            Self::Member {
                email,
                via_token: true,
                session_id,
                ..
            } => format!("{email} (token {})", &session_id.simple().to_string()[..8]),
            Self::Member { email, .. } => email.clone(),
            Self::Service { client_id, .. } => format!("service {client_id}"),
            Self::User { user_id, .. } => format!("user {user_id}"),
            Self::Deploy { repository, .. } => format!("github {repository}"),
        }
    }
}

pub fn bearer(req: &Request) -> Option<&str> {
    bearer_of(req.headers())
}

/// The bearer token in `headers`, if any.
pub fn bearer_of(headers: &axum::http::HeaderMap) -> Option<&str> {
    headers
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
}

/// What a request does, for tokens that may only read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Read,
    Write,
}

impl Access {
    /// What a request does. GETs that hand out secret values (database and cache passwords, a
    /// build's variables) count as writes: a read-only token mustn't get there.
    pub fn of_request(req: &Request) -> Self {
        if hands_out_secrets(req.uri().path()) {
            return Self::Write;
        }
        Self::of(req.method())
    }

    /// GET, HEAD and OPTIONS read; everything else writes.
    pub fn of(method: &axum::http::Method) -> Self {
        use axum::http::Method;
        if matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS) {
            Self::Read
        } else {
            Self::Write
        }
    }
}

/// Routes that answer with a secret value: a password, a build's variables, a signing secret or
/// a backend's link token.
pub fn hands_out_secrets(path: &str) -> bool {
    path.ends_with("/database/connection")
        || path.ends_with("/database/rotate-password")
        || path.ends_with("/cache/connection")
        || path.ends_with("/cache/rotate-password")
        || path.ends_with("/build-env")
        || path.ends_with("/backends/tokens")
        || (path.contains("/webhooks/") && path.ends_with("/secret"))
}

/// Whether a request deletes a whole project.
fn deletes_a_project(method: &axum::http::Method, path: &str) -> bool {
    let path = path.strip_prefix("/v1").unwrap_or(path);
    *method == axum::http::Method::DELETE
        && path
            .strip_prefix("/projects/")
            .is_some_and(|rest| !rest.trim_end_matches('/').contains('/'))
}

/// Why an AI tool may not do this, when it's one of the things the page that connects them
/// promises they never do, however much they were allowed: read a secret value, or delete a
/// project. Those need the person, in the console.
fn never_for_ai_tools(req: &Request) -> Option<&'static str> {
    if hands_out_secrets(req.uri().path()) {
        Some("AI tools can't read secret values; open the project in the console")
    } else if deletes_a_project(req.method(), req.uri().path()) {
        Some("AI tools can't delete a project; do it in the console")
    } else {
        None
    }
}

/// Refuses with `why` when the caller is an AI tool ([`never_for_ai_tools`]).
async fn refuse_ai_tool(
    state: &IdentityState,
    p: &Principal,
    why: Option<&'static str>,
) -> Result<(), Error> {
    let (
        Some(why),
        Principal::Member {
            via_token: true,
            session_id,
            ..
        }
        | Principal::Operator {
            via_token: true,
            session_id,
            ..
        },
    ) = (why, p)
    else {
        return Ok(());
    };
    if access_tokens::is_ai_tools(&state.db, *session_id).await? {
        return Err(Error::forbidden(why));
    }
    Ok(())
}

/// Where a request goes, for access tokens that reach only some areas or projects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach<'a> {
    /// Any token may come in; what it then does is checked again (the MCP server, whose tools
    /// call Floor's API with the same token).
    Any,
    /// A route in `area`, for `project` when it's one project's.
    To {
        area: Area,
        project: Option<&'a str>,
    },
    /// A route of `area` outside any one project that customers may use too (their account,
    /// their team, listing and making projects).
    Shared { area: Area },
    /// A route of `area` outside any one project that Floor's own team may use too, for its
    /// projects: what Floor's GitHub App reads, and Floor's email relay.
    FloorTeam { area: Area },
}

impl<'a> Reach<'a> {
    /// The area and project of a request path.
    pub fn of_path(path: &'a str) -> Self {
        let (area, project) = Area::of_path(path);
        Self::To { area, project }
    }

    /// A route of `area` that isn't one project's.
    pub fn area(area: Area) -> Self {
        Self::To {
            area,
            project: None,
        }
    }
}

/// Whether access token `u` may do `access` where `reach` goes; the refusal says why not.
fn token_reaches(
    u: &access_tokens::TokenUser,
    access: Access,
    reach: Reach<'_>,
) -> Result<(), String> {
    reaches(u.scope, &u.areas, &u.projects, access, reach)
}

/// Whether a token of `scope` (or `areas`), for `projects` (none: any), may do `access` there.
fn reaches(
    scope: access_tokens::Scope,
    areas: &Option<std::collections::BTreeMap<Area, access_tokens::Scope>>,
    projects: &Option<Vec<String>>,
    access: Access,
    reach: Reach<'_>,
) -> Result<(), String> {
    use access_tokens::Scope;
    let (area, project, shared) = match reach {
        Reach::Any => return Ok(()),
        Reach::To { area, project } => (area, project, false),
        Reach::Shared { area } => (area, None, true),
        Reach::FloorTeam { area } => (area, None, false),
    };
    match areas {
        Some(areas) => match areas.get(&area) {
            None => {
                let list: Vec<&str> = areas.keys().map(|a| a.as_str()).collect();
                return Err(format!(
                    "this access token reaches only {}, not {area}",
                    list.join(", ")
                ));
            }
            Some(Scope::Read) if access == Access::Write => {
                return Err(format!(
                    "this access token may only read {area}; use one that may change it"
                ));
            }
            Some(_) => {}
        },
        None if scope == Scope::Read && access == Access::Write => {
            return Err(
                "this access token is read-only; use a read-write token to change things".into(),
            );
        }
        None => {}
    }
    if let Some(projects) = projects {
        match project {
            Some(p) if projects.iter().any(|x| x == p) => {}
            Some(p) => {
                return Err(format!(
                    "this access token is for {} only, not {p}",
                    projects.join(", ")
                ));
            }
            // The CLI's releases belong to no project.
            None if area == Area::Packages => {}
            // The caller's own routes, read only: who they are, and the project list (which
            // shows only the token's projects; see `require_operator`).
            None if shared && access == Access::Read => {}
            None => {
                return Err(format!(
                    "this access token is for {} only, and this isn't one project's",
                    projects.join(", ")
                ));
            }
        }
    }
    Ok(())
}

/// An operator, or the admin token (also for modules that read the bearer token themselves).
/// `access` is what the request does and `reach` where it goes: an access token is refused
/// outside the areas and projects it lists, and for writes where it may only read.
pub async fn operator(
    state: &IdentityState,
    token: Option<&str>,
    access: Access,
    reach: Reach<'_>,
) -> Result<Principal, Error> {
    match token {
        Some(t) if t.starts_with(superusers::SESSION_PREFIX) => {
            match superusers::session(&state.db, t).await? {
                Some(s) if s.mfa_at.is_some() => Ok(Principal::Operator {
                    user_id: s.superuser_id,
                    email: s.email,
                    session_id: s.id,
                    via_token: false,
                }),
                Some(_) => Err(Error::forbidden(
                    "finish signing in first: enter the code from your authenticator app",
                )),
                None => Err(Error::Unauthorized),
            }
        }
        Some(t) if t.starts_with(superusers::TOKEN_PREFIX) => {
            match superusers::token(&state.db, t).await? {
                Some(u) => reaches(u.scope, &u.areas, &None, access, reach)
                    .map_err(Error::forbidden)
                    .map(|()| Principal::Operator {
                        user_id: u.superuser_id,
                        email: u.email,
                        session_id: u.id,
                        via_token: true,
                    }),
                None => Err(Error::Unauthorized),
            }
        }
        Some(t) if t.starts_with(access_tokens::PREFIX) => {
            match access_tokens::authenticate(&state.db, t).await? {
                // A customer's token: what the token allows, then only where they may go.
                Some(u) if u.customer => {
                    token_reaches(&u, access, reach).map_err(Error::forbidden)?;
                    let session = sessions::SessionUser {
                        session_id: u.id,
                        user_id: u.user_id,
                        email: u.email,
                        operator: false,
                        customer: true,
                        org_id: u.org_id,
                        org_active: u.org_active,
                        created_at: time::OffsetDateTime::now_utc(),
                    };
                    member(state, session, reach, true).await
                }
                // An operator's token of before: super users have tokens of their own (`fsa_`).
                Some(_) => Err(Error::forbidden(
                    "this token's account can't use the console; super users make tokens in the admin panel",
                )),
                None => Err(Error::Unauthorized),
            }
        }
        Some(t) if state.admin.matches(t) => Ok(Principal::AdminToken),
        Some(t) if state.admin.is_admin_token(t) => Err(Error::forbidden(
            "the bootstrap admin token is turned off; sign in with a super user account",
        )),
        Some(t) if t.starts_with(tokens::SESSION_PREFIX) => {
            match sessions::authenticate(&state.db, t, sessions::Kind::Console).await {
                // An operator's account is a customer in Floor's own team: super users sign in to
                // the admin panel with accounts of their own.
                Ok(Some(s)) if s.customer => member(state, s, reach, false).await,
                Ok(Some(_)) => Err(Error::forbidden(
                    "this account can't use the Floor console; super users sign in to the admin panel",
                )),
                Ok(None) => Err(Error::Unauthorized),
                Err(e) => Err(e),
            }
        }
        _ => Err(Error::Unauthorized),
    }
}

/// A customer may go where `reach` goes: routes they share with super admins, and their own team's
/// projects. Everything of Floor itself (the server, other teams, packages) is its super admins'.
async fn member(
    state: &IdentityState,
    s: sessions::SessionUser,
    reach: Reach<'_>,
    via_token: bool,
) -> Result<Principal, Error> {
    if s.org_id.is_some() && !s.org_active {
        return Err(Error::forbidden(
            "your team is suspended; reply to your welcome email to ask why",
        ));
    }
    let principal = Principal::Member {
        user_id: s.user_id,
        email: s.email,
        session_id: s.session_id,
        org_id: s.org_id,
        via_token,
    };
    match reach {
        Reach::Shared { .. } => Ok(principal),
        Reach::To {
            project: Some(slug),
            ..
        } => {
            let theirs = match s.org_id {
                Some(org) => sqlx::query_scalar::<_, bool>(
                    "SELECT EXISTS (SELECT 1 FROM core.projects WHERE slug = $1 AND org_id = $2)",
                )
                .bind(slug)
                .bind(org)
                .fetch_one(&state.db)
                .await?,
                None => false,
            };
            if theirs {
                Ok(principal)
            } else {
                // The same answer as a project that doesn't exist: other teams' names stay private.
                Err(Error::not_found(format!("project {slug:?} not found")))
            }
        }
        // The MCP server and the console's assistant: every call they then make is checked
        // again with the same token, so a customer reaches only their team's projects there too.
        Reach::Any => Ok(principal),
        Reach::FloorTeam { .. } if in_floor_team(state, &principal).await? => Ok(principal),
        Reach::FloorTeam { .. } | Reach::To { project: None, .. } => Err(Error::forbidden(
            "this part of Floor is for its super users",
        )),
    }
}

/// Routes outside one project that customers may call too (paths without `/v1`).
pub fn member_path(path: &str) -> bool {
    let path = path.strip_prefix("/v1").unwrap_or(path);
    matches!(
        path,
        "/auth/me"
            | "/auth/logout"
            | "/projects"
            | "/team"
            | "/auth/passkeys"
            | "/auth/passkeys/options"
            | "/access-tokens"
            | "/ai-tools"
    ) || path.starts_with("/auth/passkeys/")
        || path.starts_with("/ai-tools/")
        || path.starts_with("/team/")
        || path.starts_with("/access-tokens/")
        || path.starts_with("/auth/cli/")
}

/// Floor-wide routes Floor's own team uses for its projects: picking a repository Floor's GitHub
/// App reads, and the email relay's domains.
fn floor_team_path(path: &str) -> bool {
    let path = path.strip_prefix("/v1").unwrap_or(path);
    ["/github/repositories", "/email"].iter().any(|p| {
        path.strip_prefix(p)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    })
}

/// Whether this customer is in Floor's own team (`floor`), the people who run this Floor.
pub async fn in_floor_team(state: &IdentityState, p: &Principal) -> Result<bool, Error> {
    let Principal::Member {
        org_id: Some(org), ..
    } = p
    else {
        return Ok(false);
    };
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM identity.orgs WHERE id = $1 AND slug = 'floor')",
    )
    .bind(org)
    .fetch_one(&state.db)
    .await?)
}

/// A product token: a service token whose client still exists and still belongs to its project,
/// or (with `users`) the access token of an active user.
async fn product_token(
    state: &IdentityState,
    token: &str,
    users: bool,
) -> Result<Principal, Error> {
    let claims = keys::verify(&state.db, token, &state.issuer)
        .await
        .map_err(|_| Error::Unauthorized)?;
    let Some(project) = claims["project"].as_str() else {
        return Err(Error::Unauthorized);
    };
    match claims["token_use"].as_str() {
        Some("service") => {
            let Some(client_id) = claims["client_id"].as_str() else {
                return Err(Error::Unauthorized);
            };
            let current: Option<String> = sqlx::query_scalar(
                "SELECT p.slug FROM identity.oidc_clients c JOIN core.projects p ON p.id = c.project_id
                 WHERE c.client_id = $1 AND c.kind = 'service'",
            )
            .bind(client_id)
            .fetch_optional(&state.db)
            .await?;
            if current.as_deref() != Some(project) {
                return Err(Error::Unauthorized);
            }
            Ok(Principal::Service {
                client_id: client_id.to_owned(),
                project: project.to_owned(),
            })
        }
        Some("access") if users => {
            let user_id = claims["sub"]
                .as_str()
                .and_then(|s| s.parse::<Uuid>().ok())
                .ok_or(Error::Unauthorized)?;
            // A project's own user (auth module), or a Floor account.
            let active: Option<bool> = if claims["pool"] == "project" {
                sqlx::query_scalar(
                    "SELECT u.status = 'active' FROM auth.users u JOIN core.projects p ON p.id = u.project_id
                      WHERE u.id = $1 AND p.slug = $2",
                )
                .bind(user_id)
                .bind(project)
                .fetch_optional(&state.db)
                .await?
            } else {
                sqlx::query_scalar("SELECT status = 'active' FROM identity.users WHERE id = $1")
                    .bind(user_id)
                    .fetch_optional(&state.db)
                    .await?
            };
            if active != Some(true) {
                return Err(Error::Unauthorized);
            }
            Ok(Principal::User {
                user_id,
                project: project.to_owned(),
            })
        }
        _ => Err(Error::Unauthorized),
    }
}

/// Who may use project `slug`: an operator or the admin token, a service token of that project,
/// or (with `users`) a signed-in user of that project. `area` is the part of the project the
/// request touches, for access tokens that reach only some.
pub async fn project_access(
    state: &IdentityState,
    token: Option<&str>,
    slug: &str,
    users: bool,
    access: Access,
    area: Area,
) -> Result<Principal, Error> {
    match token {
        Some(t)
            if !state.admin.is_admin_token(t)
                && !t.starts_with(tokens::SESSION_PREFIX)
                && !t.starts_with(access_tokens::PREFIX)
                && !t.starts_with(superusers::SESSION_PREFIX)
                && !t.starts_with(superusers::TOKEN_PREFIX) =>
        {
            match product_token(state, t, users).await? {
                Principal::Service { project, .. } | Principal::User { project, .. }
                    if project != slug =>
                {
                    Err(Error::forbidden("this token belongs to another project"))
                }
                p => Ok(p),
            }
        }
        _ => {
            let reach = Reach::To {
                area,
                project: Some(slug),
            };
            operator(state, token, access, reach).await
        }
    }
}

/// Who may deploy to project `slug`: a deploy token for it (from a linked repo's CI), or
/// anyone [`project_access`] lets in.
pub async fn deploy_access(
    state: &IdentityState,
    token: Option<&str>,
    slug: &str,
    access: Access,
    area: Area,
) -> Result<Principal, Error> {
    if let Some(t) = token.filter(|t| !t.starts_with(tokens::SESSION_PREFIX))
        && let Ok(claims) = keys::verify(&state.db, t, &state.issuer).await
        && claims["token_use"] == "deploy"
    {
        if claims["project"].as_str() != Some(slug) {
            return Err(Error::forbidden(
                "this deploy token belongs to another project",
            ));
        }
        return Ok(Principal::Deploy {
            project: slug.to_owned(),
            repository: claims["repository"].as_str().unwrap_or_default().to_owned(),
            environment: claims["environment"]
                .as_str()
                .unwrap_or("preview")
                .to_owned(),
            pr: claims["pr"].as_i64().and_then(|n| i32::try_from(n).ok()),
        });
    }
    project_access(state, token, slug, false, access, area).await
}

/// Middleware for deploy routes under `/projects/{slug}/…`.
pub async fn require_deployer(
    State(state): State<IdentityState>,
    Path(params): Path<HashMap<String, String>>,
    mut req: Request,
    next: Next,
) -> Response {
    let slug = params.get("slug").map(String::as_str).unwrap_or_default();
    let area = Area::of_path(req.uri().path()).0;
    let never = never_for_ai_tools(&req);
    match deploy_access(&state, bearer(&req), slug, Access::of_request(&req), area).await {
        Ok(p) => {
            if let Err(e) = refuse_ai_tool(&state, &p, never).await {
                return e.into_response();
            }
            scope(&mut req, &p);
            req.extensions_mut().insert(p.clone());
            with_principal(next.run(req).await, p)
        }
        Err(e) => e.into_response(),
    }
}

/// Middleware for every operator-only route.
pub async fn require_operator(
    State(state): State<IdentityState>,
    mut req: Request,
    next: Next,
) -> Response {
    let path = req.uri().path();
    let reach = match Reach::of_path(path) {
        Reach::To {
            area,
            project: None,
        } if member_path(path) => Reach::Shared { area },
        Reach::To {
            area,
            project: None,
        } if floor_team_path(path) => Reach::FloorTeam { area },
        r => r,
    };
    let listing = req.method() == axum::http::Method::GET
        && matches!(path.trim_end_matches('/'), "/v1/projects" | "/projects");
    let never = never_for_ai_tools(&req);
    match operator(&state, bearer(&req), Access::of_request(&req), reach).await {
        Ok(p) => {
            if let Err(e) = refuse_ai_tool(&state, &p, never).await {
                return e.into_response();
            }
            scope(&mut req, &p);
            // A token for some projects lists only those.
            if listing
                && let Some(t) = bearer(&req).filter(|t| t.starts_with(access_tokens::PREFIX))
            {
                match access_tokens::authenticate(&state.db, t).await {
                    Ok(Some(u)) => {
                        if let Some(projects) = u.projects {
                            req.extensions_mut()
                                .insert(floor_core::ProjectFilter(projects));
                        }
                    }
                    Ok(None) => return Error::Unauthorized.into_response(),
                    Err(e) => return e.into_response(),
                }
            }
            req.extensions_mut().insert(p.clone());
            with_principal(next.run(req).await, p)
        }
        Err(e) => e.into_response(),
    }
}

/// Middleware for Floor's own API (`/v1/admin`): super users and the admin token. A customer is
/// refused whatever their team or token reaches.
pub async fn require_superuser(
    State(state): State<IdentityState>,
    mut req: Request,
    next: Next,
) -> Response {
    let reach = Reach::area(Area::of_path(req.uri().path()).0);
    match operator(&state, bearer(&req), Access::of_request(&req), reach).await {
        Ok(p @ (Principal::Operator { .. } | Principal::AdminToken)) => {
            req.extensions_mut().insert(p.clone());
            with_principal(next.run(req).await, p)
        }
        Ok(_) => Error::forbidden("this part of Floor is for its super users").into_response(),
        Err(e) => e.into_response(),
    }
}

/// Whether `token` is a super user's (a session or an access token of theirs), by its prefix.
pub fn is_superusers(token: &str) -> bool {
    token.starts_with(superusers::SESSION_PREFIX) || token.starts_with(superusers::TOKEN_PREFIX)
}

/// A customer's requests carry their team, for routes that list or make things across
/// projects.
fn scope(req: &mut Request, p: &Principal) {
    if let Principal::Member { org_id, .. } = p {
        req.extensions_mut()
            .insert(floor_core::TeamScope { org_id: *org_id });
    }
}

/// The caller rides back on the response too, for layers outside auth (the audit log).
fn with_principal(mut res: Response, p: Principal) -> Response {
    res.extensions_mut().insert(p);
    res
}

/// Middleware for routes under `/projects/{slug}/…` that a product's backend may call: an
/// operator, or a service token of that same project.
pub async fn require_project_caller(
    State(state): State<IdentityState>,
    Path(params): Path<HashMap<String, String>>,
    mut req: Request,
    next: Next,
) -> Response {
    let slug = params.get("slug").map(String::as_str).unwrap_or_default();
    let area = Area::of_path(req.uri().path()).0;
    let never = never_for_ai_tools(&req);
    match project_access(
        &state,
        bearer(&req),
        slug,
        false,
        Access::of_request(&req),
        area,
    )
    .await
    {
        Ok(p) => {
            if let Err(e) = refuse_ai_tool(&state, &p, never).await {
                return e.into_response();
            }
            scope(&mut req, &p);
            req.extensions_mut().insert(p.clone());
            with_principal(next.run(req).await, p)
        }
        Err(e) => e.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn admin_token_can_be_turned_off() {
        let t = AdminToken::new("a-very-long-admin-token-for-tests-123");
        assert!(t.matches("a-very-long-admin-token-for-tests-123"));
        assert!(t.last_used().is_some());
        t.set_enabled(false);
        assert!(!t.matches("a-very-long-admin-token-for-tests-123"));
        assert!(t.is_admin_token("a-very-long-admin-token-for-tests-123"));
        assert!(!t.is_admin_token("something-else"));
    }

    #[test]
    fn requests_that_hand_out_secrets_or_delete_projects() {
        use axum::http::Method;
        for path in [
            "/v1/projects/sl/build-env",
            "/v1/projects/sl/database/connection",
            "/projects/sl/cache/rotate-password",
            "/v1/projects/sl/webhooks/0198/secret",
            "/v1/projects/sl/backends/tokens",
        ] {
            assert!(hands_out_secrets(path), "{path}");
        }
        for path in [
            "/v1/projects/sl/secrets",
            "/v1/projects/sl/webhooks/0198",
            "/v1/projects/sl/devices/lamp-1/connection",
        ] {
            assert!(!hands_out_secrets(path), "{path}");
        }
        assert!(deletes_a_project(&Method::DELETE, "/v1/projects/sl"));
        assert!(deletes_a_project(&Method::DELETE, "/projects/sl/"));
        assert!(!deletes_a_project(&Method::PATCH, "/v1/projects/sl"));
        assert!(!deletes_a_project(
            &Method::DELETE,
            "/v1/projects/sl/secrets/A"
        ));
    }

    #[test]
    fn admin_token_matches_only_exact_value() {
        let t = AdminToken::new("a-very-long-admin-token-for-tests-123");
        assert!(t.matches("a-very-long-admin-token-for-tests-123"));
        assert!(!t.matches("a-very-long-admin-token-for-tests-12"));
        assert!(!t.matches(""));
    }
}
