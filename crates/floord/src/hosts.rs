//! Floor's own API, for its super users: everything that isn't one project's or one team's, at
//! `/v1/admin`. On a Floor whose admin panel has an address of its own (`server.admin_url`) it
//! answers there and nowhere else, and super users' tokens work there and nowhere else. A
//! self-hosted Floor has one address, which answers everything.
//!
//! These routes were at `/v1/…` before, next to customers'; the old paths answer 410 with the
//! new one.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Query, Request, State};
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use floor::api::{ErrorBody, ErrorDetail};
use floor_core::{Error, addresses};
use floor_identity::auth::{bearer, is_superusers};

/// The admin panel's own address.
#[derive(Clone)]
pub struct AdminHost {
    host: Arc<str>,
    url: Arc<str>,
}

impl AdminHost {
    /// The address without its port, as requests name it.
    pub fn host(&self) -> String {
        self.host.to_string()
    }

    /// From `server.admin_url`, which the config has checked is an origin.
    pub fn new(admin_url: &str) -> Self {
        let url = admin_url.trim_end_matches('/');
        let host = url.split_once("://").map_or(url, |(_, host)| host);
        Self {
            host: without_port(host).to_ascii_lowercase().into(),
            url: url.into(),
        }
    }
}

/// The hostnames that are Floor's own, whatever a project lists.
#[derive(Clone)]
pub struct OwnHosts {
    db: sqlx::PgPool,
    hosts: Arc<[String]>,
}

impl OwnHosts {
    pub fn new<'a>(db: &sqlx::PgPool, urls: impl IntoIterator<Item = Option<&'a String>>) -> Self {
        let hosts = urls.into_iter().flatten().map(|url| {
            let rest = url.split_once("://").map_or(url.as_str(), |(_, rest)| rest);
            let host = rest.split('/').next().unwrap_or(rest);
            without_port(host).to_ascii_lowercase()
        });
        Self {
            db: db.clone(),
            hosts: hosts.collect(),
        }
    }
}

/// The layer that sees whose hostname a device or a project's app calls: for what Floor itself
/// answers there ([`addresses::floors`]) the request carries the [`floor_core::ProjectAddress`],
/// and the handlers serve that project only. A path that names another project isn't there.
pub async fn at_project_address(
    State(own): State<OwnHosts>,
    mut req: Request,
    next: Next,
) -> Response {
    if let Some(floors) = addresses::floors(req.method(), req.uri().path(), req.headers())
        && let Some(host) = addresses::host_of(req.headers())
        && !own.hosts.contains(&host)
    {
        match addresses::project_at(&own.db, &host).await {
            Ok(Some(at)) if floors.is_for(&at.project) => {
                req.extensions_mut().insert(at);
            }
            Ok(Some(at)) => {
                return Error::not_found(format!(
                    "{} serves the project {:?} only",
                    at.hostname, at.project
                ))
                .into_response();
            }
            Ok(None) => {}
            // Not as if it were Floor's own address, which serves every project.
            Err(e) => return e.into_response(),
        }
    }
    next.run(req).await
}

fn without_port(host: &str) -> &str {
    match host.rsplit_once(':') {
        Some((h, port)) if port.bytes().all(|b| b.is_ascii_digit()) => h,
        _ => host,
    }
}

/// The layer around everything floord answers: keeps the admin API and super users' tokens to the
/// admin panel's address. This keeps the two apart; who may call what is still checked behind it.
pub async fn keep_apart(State(admin): State<AdminHost>, req: Request, next: Next) -> Response {
    let host = floor_deploys::sites::host_of(&req);
    let host = host.as_deref().unwrap_or_default();
    // Scripts on the server itself (install.sh) call floord without going through an address.
    let here = matches!(host, "localhost" | "127.0.0.1" | "[::1]");
    if here || host == &*admin.host {
        return next.run(req).await;
    }
    if is_admin(req.uri().path()) {
        return Error::not_found(format!("Floor's admin API is at {}/v1/admin", admin.url))
            .into_response();
    }
    if bearer(&req).is_some_and(is_superusers) || in_url(&req).as_deref().is_some_and(is_superusers)
    {
        return Error::forbidden(format!(
            "super users' sign-ins and tokens work at {} only; here, use an account in a team",
            admin.url
        ))
        .into_response();
    }
    next.run(req).await
}

/// A token in the URL, which realtime's streams take from browsers.
fn in_url(req: &Request) -> Option<String> {
    #[derive(serde::Deserialize)]
    struct Token {
        access_token: Option<String>,
    }
    Query::<Token>::try_from_uri(req.uri())
        .ok()
        .and_then(|Query(q)| q.access_token)
}

fn is_admin(path: &str) -> bool {
    path.strip_prefix("/v1/admin")
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// What moved from `/v1/…` to `/v1/admin/…`, by the path's first part.
const MOVED: &[&str] = &[
    "ai",
    "alerts",
    "audit",
    "backups",
    "blobs",
    "caches",
    "cron",
    "databases",
    "deployments",
    "devices",
    "early-access",
    "feature-requests",
    "gateway",
    "ingest",
    "invites",
    "kv",
    "limits",
    "logs",
    "media",
    "messages",
    "metrics",
    "orgs",
    "packages",
    "queues",
    "realtime",
    "releases",
    "repos",
    "settings",
    "templates",
    "users",
    "webhooks",
];

/// Where a path of before is now.
fn moved(path: &str) -> Option<String> {
    let path = path.strip_prefix("/v1").unwrap_or(path);
    let path = path.trim_start_matches('/');
    let (first, rest) = path
        .find('/')
        .map_or((path, ""), |slash| path.split_at(slash));
    if !MOVED.contains(&first) {
        return None;
    }
    if first != "gateway" {
        return Some(format!("/v1/admin/{first}{rest}"));
    }
    // The gateway's part is named for what it holds, and its domains are now addresses.
    let rest = match rest.strip_prefix("/domains") {
        Some(after) if after.is_empty() || after.starts_with('/') => format!("/addresses{after}"),
        _ => rest.to_owned(),
    };
    Some(format!("/v1/admin/domains{rest}"))
}

/// Answers a path no route has: 410 with the new path for one that moved, else 404. The console
/// never sees its index.html for an API path.
pub async fn unknown(admin: Option<AdminHost>, req: Request) -> Response {
    let Some(path) = moved(req.uri().path()) else {
        return Error::not_found("no such API endpoint").into_response();
    };
    let base = admin.as_ref().map_or("", |a| &*a.url);
    let body = ErrorBody {
        error: ErrorDetail {
            code: "moved".into(),
            message: format!(
                "this moved to {base}{path}; if the floor CLI said this, install its newest version"
            ),
        },
    };
    (StatusCode::GONE, Json(body)).into_response()
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::Method;
    use axum::routing::{get, post};
    use axum::{Router, middleware};
    use floor_core::MIGRATOR;
    use floor_identity::{AdminToken, IdentityState, require_operator, require_superuser};
    use http_body_util::BodyExt;
    use sqlx::PgPool;
    use tower::ServiceExt;

    use super::*;

    const ADMIN: &str = "test-admin-token-test-admin-token-0000";
    const KEY: &str = "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=";

    #[test]
    fn old_paths_point_at_the_new_ones() {
        for (old, new) in [
            ("/v1/users", "/v1/admin/users"),
            ("/users/abc/roles", "/v1/admin/users/abc/roles"),
            ("/v1/gateway", "/v1/admin/domains"),
            ("/v1/gateway/routes/7", "/v1/admin/domains/routes/7"),
            (
                "/v1/gateway/domains/sl.test/check",
                "/v1/admin/domains/addresses/sl.test/check",
            ),
        ] {
            assert_eq!(moved(old).as_deref(), Some(new), "{old}");
        }
        for path in [
            "/v1/projects/sl/devices",
            "/v1/admin/nope",
            "/v1/usersx",
            "/",
        ] {
            assert_eq!(moved(path), None, "{path}");
        }
    }

    #[test]
    fn the_admin_api_is_told_by_its_whole_first_part() {
        assert!(is_admin("/v1/admin"));
        assert!(is_admin("/v1/admin/users"));
        assert!(!is_admin("/v1/administrators"));
        assert!(!is_admin("/admin/users"));
    }

    #[test]
    fn the_admin_address_loses_its_port() {
        let a = AdminHost::new("https://Admin.floor.test:8443/");
        assert_eq!(&*a.host, "admin.floor.test");
        assert_eq!(&*a.url, "https://Admin.floor.test:8443");
    }

    /// Floor's own accounts and a customer's routes, mounted as floord mounts them.
    fn app(db: &PgPool, admin_url: Option<&str>) -> Router {
        let identity = IdentityState::new(
            db.clone(),
            AdminToken::new(ADMIN),
            floor_core::SecretBox::from_base64(KEY).unwrap(),
            "https://floor.test",
        );
        let admin_host = admin_url.map(AdminHost::new);
        let admin = floor_identity::http::admin_router(identity.clone()).layer(
            middleware::from_fn_with_state(identity.clone(), require_superuser),
        );
        let old = admin_host.clone();
        let v1 = floor_identity::http::operator_router(identity.clone())
            .layer(middleware::from_fn_with_state(
                identity.clone(),
                require_operator,
            ))
            .nest("/admin", admin)
            .merge(floor_identity::http::public_router(identity))
            .fallback(move |req: Request| unknown(old.clone(), req));
        let app = Router::new()
            .nest("/v1", v1)
            .route("/healthz", get(|| async { "ok" }))
            .route("/mcp", post(|| async { "ok" }));
        match admin_host {
            Some(a) => app.layer(middleware::from_fn_with_state(a, keep_apart)),
            None => app,
        }
    }

    async fn ask(app: &Router, host: &str, path: &str, token: Option<&str>) -> (u16, String) {
        send(app, Method::GET, host, path, token, None).await
    }

    async fn send(
        app: &Router,
        method: Method,
        host: &str,
        path: &str,
        token: Option<&str>,
        body: Option<serde_json::Value>,
    ) -> (u16, String) {
        let mut req = Request::builder()
            .method(method)
            .uri(path)
            .header("host", host)
            .header("content-type", "application/json");
        if let Some(t) = token {
            req = req.header("authorization", format!("Bearer {t}"));
        }
        let body = body.map_or_else(Body::empty, |b| Body::from(b.to_string()));
        let res = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
        let status = res.status().as_u16();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (status, String::from_utf8_lossy(&bytes).into_owned())
    }

    /// A super user's session and a customer's.
    async fn people(app: &Router, db: &PgPool, host: &str) -> (String, String) {
        let admin = Some(ADMIN);
        let make =
            |path: &'static str, body| send(app, Method::POST, host, path, admin, Some(body));
        let (s, b) = make(
            "/v1/admin/orgs",
            serde_json::json!({"slug": "kestrel", "name": "Kestrel"}),
        )
        .await;
        assert_eq!(s, 201, "{b}");
        let (s, b) = make(
            "/v1/admin/users",
            serde_json::json!({"email": "sara@example.com", "name": "Sara", "org": "kestrel",
                "team_role": "owner", "password": "a-long-enough-password", "roles": []}),
        )
        .await;
        assert_eq!(s, 201, "{b}");
        let (s, b) = send(
            app,
            Method::POST,
            "floor.test",
            "/v1/auth/login",
            None,
            Some(serde_json::json!({"email": "sara@example.com", "password": "a-long-enough-password"})),
        )
        .await;
        assert_eq!(s, 200, "{b}");
        let signed: serde_json::Value = serde_json::from_str(&b).unwrap();
        let customer = signed["token"].as_str().unwrap().to_owned();

        let owner: uuid::Uuid = sqlx::query_scalar(
            "INSERT INTO identity.superusers (id, email, name, status)
             VALUES (gen_random_uuid(), 'owner@example.com', 'Owner', 'active') RETURNING id",
        )
        .fetch_one(db)
        .await
        .unwrap();
        let token = "fsu_a-test-session".to_owned();
        sqlx::query(
            "INSERT INTO identity.superuser_sessions
                 (id, superuser_id, token_hash, mfa_at, expires_at)
             VALUES (gen_random_uuid(), $1, $2, now(), now() + interval '1 hour')",
        )
        .bind(owner)
        .bind(floor_identity::tokens::hash(&token))
        .execute(db)
        .await
        .unwrap();
        (token, customer)
    }

    #[sqlx::test(migrator = "MIGRATOR")]
    async fn each_address_answers_its_own(db: PgPool) {
        let app = app(&db, Some("https://admin.floor.test"));
        let (superuser, customer) = people(&app, &db, "admin.floor.test").await;
        let (superuser, customer) = (Some(superuser.as_str()), Some(customer.as_str()));

        // The admin API: on its own address, for super users.
        let (s, b) = ask(&app, "admin.floor.test", "/v1/admin/users", superuser).await;
        assert_eq!(s, 200, "{b}");
        let port = "Admin.Floor.test:443";
        assert_eq!(ask(&app, port, "/v1/admin/users", superuser).await.0, 200);
        assert_eq!(
            ask(&app, "admin.floor.test", "/v1/admin/users", None)
                .await
                .0,
            401
        );
        assert_eq!(
            ask(&app, "admin.floor.test", "/v1/admin/users", customer)
                .await
                .0,
            403
        );
        // On the server itself, install.sh's calls.
        let here = "127.0.0.1:8080";
        assert_eq!(ask(&app, here, "/v1/admin/users", Some(ADMIN)).await.0, 200);

        // Anywhere else it isn't there, whoever asks; the answer says where it is.
        for token in [superuser, customer, Some(ADMIN), None] {
            let (s, b) = ask(&app, "floor.test", "/v1/admin/users", token).await;
            assert_eq!(s, 404);
            assert!(b.contains("https://admin.floor.test/v1/admin"), "{b}");
        }
        assert_eq!(
            ask(&app, "floor.test", "/v1/admin/me", superuser).await.0,
            404
        );

        // A super user's token does nothing on the app's address, its AI tools included.
        let (s, b) = ask(&app, "floor.test", "/v1/auth/me", superuser).await;
        assert_eq!(s, 403, "{b}");
        let (s, _) = send(&app, Method::POST, "floor.test", "/mcp", superuser, None).await;
        assert_eq!(s, 403);
        // Nor in the URL, where realtime's streams take one, however it's written.
        for token in ["fsu_a-test-session", "%66su_a-test-session"] {
            let path = format!("/healthz?topic=a&access_token={token}");
            let (s, b) = ask(&app, "floor.test", &path, None).await;
            assert_eq!(s, 403, "{b}");
            assert_eq!(ask(&app, "admin.floor.test", &path, None).await.0, 200);
        }
        let theirs = "/healthz?access_token=fls_a-session";
        assert_eq!(ask(&app, "floor.test", theirs, None).await.0, 200);
        assert_eq!(
            ask(&app, "floor.test", "/v1/auth/me", customer).await.0,
            200
        );
        assert_eq!(ask(&app, "floor.test", "/healthz", None).await.0, 200);

        // The old paths say where they went.
        let (s, b) = ask(&app, "floor.test", "/v1/gateway/routes", customer).await;
        assert_eq!(s, 410);
        assert!(
            b.contains("https://admin.floor.test/v1/admin/domains/routes"),
            "{b}"
        );
        assert_eq!(ask(&app, "floor.test", "/v1/nope", None).await.0, 404);
    }

    #[sqlx::test(migrator = "MIGRATOR")]
    async fn one_address_answers_everything(db: PgPool) {
        let app = app(&db, None);
        let (superuser, customer) = people(&app, &db, "floor.test").await;
        let (superuser, customer) = (Some(superuser.as_str()), Some(customer.as_str()));
        assert_eq!(
            ask(&app, "floor.test", "/v1/admin/users", superuser)
                .await
                .0,
            200
        );
        assert_eq!(
            ask(&app, "floor.test", "/v1/auth/me", superuser).await.0,
            200
        );
        assert_eq!(
            ask(&app, "floor.test", "/v1/admin/users", customer).await.0,
            403
        );
        let (s, b) = ask(&app, "floor.test", "/v1/users", superuser).await;
        assert_eq!(s, 410);
        assert!(b.contains("moved to /v1/admin/users"), "{b}");
    }

    /// Only what Floor answers itself, at a project's hostname that isn't Floor's own, is that
    /// project's.
    #[sqlx::test(migrator = "MIGRATOR")]
    async fn a_projects_address_is_told_from_floors(db: PgPool) {
        floor_core::projects::create(
            &db,
            floor::api::CreateProject {
                slug: "gate".into(),
                name: "Gate".into(),
                hostnames: vec!["gate.example.com".into(), "floor.test".into()],
            },
        )
        .await
        .unwrap();
        let (issuer, admin) = (
            "https://Floor.test:8443".to_owned(),
            "https://admin.floor.test/".to_owned(),
        );
        let own = OwnHosts::new(&db, [Some(&issuer), Some(&admin), None]);
        let app = Router::new()
            .fallback(
                |at: Option<axum::Extension<floor_core::ProjectAddress>>| async move {
                    at.map_or_else(|| "floor".to_owned(), |a| a.project.clone())
                },
            )
            .layer(middleware::from_fn_with_state(own, at_project_address));
        let whose =
            async |host: &str, path: &str| send(&app, Method::POST, host, path, None, None).await.1;
        let token = "/v1/devices/token";
        assert_eq!(whose("gate.example.com", token).await, "gate");
        assert_eq!(whose("Gate.example.com:8443", token).await, "gate");
        assert_eq!(whose("gate.example.com", "/v1/projects").await, "floor");
        for host in ["floor.test", "admin.floor.test", "127.0.0.1:8080"] {
            assert_eq!(whose(host, token).await, "floor", "{host}");
        }
        // Sign-in and live updates: the project's own there, and every project's on Floor's.
        for path in ["/auth/v1/gate/token", "/v1/projects/gate/realtime/sse"] {
            assert_eq!(whose("gate.example.com", path).await, "gate");
            assert_eq!(whose("floor.test", path).await, "floor");
        }
        for path in ["/auth/v1/lamp/token", "/v1/projects/lamp/realtime/sse"] {
            let (status, body) =
                send(&app, Method::POST, "gate.example.com", path, None, None).await;
            assert_eq!(status, 404, "{path}");
            assert!(body.contains("gate.example.com serves"), "{body}");
            assert_eq!(whose("floor.test", path).await, "floor");
        }
    }
}
