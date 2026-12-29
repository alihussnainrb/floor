use std::path::PathBuf;
use std::time::Duration;

use axum::extract::State;
use axum::http::header::AUTHORIZATION;
use axum::http::{HeaderName, HeaderValue, StatusCode, header};
use axum::response::IntoResponse;
use axum::routing::get;
use axum::{Extension, Json, Router, middleware};
use floor::api::{Health, HealthCheck, HealthStatus};
use floor_core::CoreState;
use sqlx::PgPool;
use tokio::net::TcpListener;
use tokio::sync::watch;
use tower::{ServiceBuilder, ServiceExt};
use tower_http::catch_panic::CatchPanicLayer;
use tower_http::request_id::{MakeRequestUuid, PropagateRequestIdLayer, SetRequestIdLayer};
use tower_http::sensitive_headers::SetSensitiveRequestHeadersLayer;
use tower_http::services::{ServeDir, ServeFile};
use tower_http::set_header::SetResponseHeaderLayer;
use tower_http::trace::TraceLayer;

use floor_ai::AiState;
use floor_data::DataState;
use floor_gateway::GatewayState;
use floor_identity::{IdentityState, require_operator, require_project_caller, require_superuser};
use floor_jobs::JobsState;
use floor_media::MediaState;
use floor_notify::NotifyState;
use floor_realtime::RealtimeState;
use floor_releases::ReleasesState;
use floor_webhooks::WebhooksState;

use crate::config::ServerConfig;
use crate::telemetry;

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The console's Content-Security-Policy. Map tiles, camera streams (WHEP) and fonts come from
/// other origins over https; MapLibre runs its workers from blobs.
// Paddle's checkout is the one outside script and frame: card details go into Paddle's own
// page (in a frame), never the console's.
const CONSOLE_CSP: &str = "default-src 'self'; script-src 'self' https://cdn.paddle.com; \
    style-src 'self' 'unsafe-inline' https://cdn.paddle.com https://sandbox-cdn.paddle.com; \
    img-src 'self' data: blob: https:; font-src 'self' data: https:; \
    connect-src 'self' https: wss:; media-src 'self' blob: https:; worker-src 'self' blob:; \
    frame-src 'self' https://buy.paddle.com https://sandbox-buy.paddle.com; \
    frame-ancestors 'none'; base-uri 'none'; form-action 'self'; object-src 'none'";
const MAX_BODY_BYTES: usize = 1024 * 1024;
const REQUEST_ID: HeaderName = HeaderName::from_static("x-request-id");

pub struct AppParts {
    pub core: CoreState,
    /// Where projects get addresses of their own (`deploys.projects_domain`).
    pub projects_domain: Option<floor_core::ProjectsDomain>,
    pub identity: IdentityState,
    pub data: DataState,
    pub jobs: JobsState,
    pub realtime: RealtimeState,
    pub telemetry: floor_devices::telemetry::Telemetry,
    pub webhooks: WebhooksState,
    pub notify: NotifyState,
    pub auth: floor_auth::AuthState,
    pub gateway: GatewayState,
    pub engine: floor_engine::EngineState,
    pub media: MediaState,
    pub releases: ReleasesState,
    pub ai: AiState,
    pub ops: floor_ops::OpsState,
    pub deploys: floor_deploys::DeploysState,
    pub packages: floor_packages::PackagesState,
    pub settings: crate::settings::SettingsState,
    pub billing: crate::billing::BillingState,
    pub console_dir: Option<PathBuf>,
    /// Origins allowed to call the API from browsers elsewhere (`server.cors_origins`).
    pub cors_origins: Vec<String>,
}

pub fn app(parts: AppParts, request_timeout: Duration) -> Router {
    let own_hosts = crate::hosts::OwnHosts::new(
        &parts.core.db,
        [
            Some(&parts.identity.issuer),
            parts.settings.admin_url.as_ref(),
        ],
    );
    let db = parts.core.db.clone();
    let identity = parts.identity;
    let identity_root = identity.clone();
    let ai = parts.ai.config.clone();
    // Everything under /v1 needs someone signed in to the console (or the admin token), except
    // routes a project's own service clients may call, and sign-in, one-time links and device
    // calls, which are merged in after the auth layer.
    let project_api = floor_data::http::project_router(parts.data.clone())
        .merge(floor_jobs::http::project_router(parts.jobs.clone()))
        .merge(floor_realtime::control::router(parts.realtime.clone()))
        .merge(floor_realtime::connect::project_router(
            parts.realtime.clone(),
        ))
        .merge(floor_webhooks::http::project_router(parts.webhooks.clone()))
        .merge(floor_media::http::project_router(parts.media.clone()))
        .merge(floor_releases::http::project_router(parts.releases.clone()))
        .merge(floor_ai::http::project_router(parts.ai.clone()))
        .merge(floor_notify::http::project_router(parts.notify.clone()))
        .layer(middleware::from_fn_with_state(
            identity.clone(),
            require_project_caller,
        ));
    let admin_host = parts
        .settings
        .admin_url
        .as_deref()
        .map(crate::hosts::AdminHost::new);
    let unknown = {
        let admin = admin_host.clone();
        move |req: axum::extract::Request| crate::hosts::unknown(admin.clone(), req)
    };
    // Floor's own API, across teams and projects: super users only.
    let admin = floor_identity::http::admin_router(identity.clone())
        .merge(floor_devices::http::admin_router(identity.clone()))
        .merge(floor_data::http::admin_router(parts.data.clone()))
        .merge(floor_jobs::http::admin_router(parts.jobs))
        .merge(floor_webhooks::http::admin_router(parts.webhooks))
        .merge(floor_notify::http::admin_router(parts.notify.clone()))
        .merge(floor_gateway::http::admin_router(parts.gateway.clone()))
        .merge(floor_media::http::admin_router(parts.media))
        .merge(floor_releases::http::admin_router(parts.releases))
        .merge(floor_ai::http::admin_router(parts.ai))
        .merge(floor_ops::http::admin_router(parts.ops.clone()))
        .merge(floor_deploys::http::admin_router(parts.deploys.clone()))
        .merge(floor_packages::http::admin_router(parts.packages.clone()))
        .merge(floor_realtime::http::admin_router(parts.realtime.clone()))
        .merge(crate::settings::router(parts.settings.clone()))
        .merge(crate::admin::router(parts.settings.clone()))
        .merge(crate::billing::http::admin_router(parts.billing.clone()))
        .layer(middleware::from_fn_with_state(
            identity.clone(),
            require_superuser,
        ));
    // Projects' and teams' routes: their people, and super users.
    let projects = floor_core::http::router(parts.core);
    let projects = match parts.projects_domain {
        Some(domain) => projects.layer(Extension(domain)),
        None => projects,
    };
    let v1 = projects
        .merge(floor_identity::http::operator_router(identity.clone()))
        .merge(floor_auth::admin::operator_router(parts.auth.clone()))
        .merge(floor_devices::http::operator_router(identity.clone()))
        .merge(floor_devices::iot::operator_router(
            floor_devices::iot::IotState {
                db: db.clone(),
                telemetry: parts.telemetry.clone(),
            },
        ))
        .merge(floor_data::http::operator_router(parts.data))
        .merge(floor_notify::http::operator_router(parts.notify.clone()))
        .merge(floor_engine::http::operator_router(parts.engine.clone()))
        .merge(floor_ops::http::operator_router(parts.ops))
        .merge(floor_deploys::http::operator_router(parts.deploys.clone()))
        .merge(floor_gateway::http::project_router(parts.gateway.clone()))
        .merge(crate::billing::http::team_router(parts.billing.clone()))
        .layer(middleware::from_fn_with_state(
            identity.clone(),
            require_operator,
        ))
        .merge(project_api)
        .nest("/admin", admin)
        // CI deploys with a deploy token from its GitHub OIDC token, besides operators and
        // service tokens.
        .merge(
            floor_deploys::http::deployer_router(parts.deploys.clone()).layer(
                middleware::from_fn_with_state(identity.clone(), floor_identity::require_deployer),
            ),
        )
        .merge(floor_deploys::http::public_router(parts.deploys.clone()))
        // Backends' link over a WebSocket: the link token in the hello says who it is.
        .merge(floor_engine::http::public_router(parts.engine.clone()))
        // Realtime authenticates in its handlers (browsers pass ?access_token=).
        .merge(floor_realtime::http::router(parts.realtime.clone()))
        // Floor Connect's WebSockets: single-use tickets instead of tokens.
        .merge(floor_realtime::connect::public_router(
            parts.realtime.clone(),
        ))
        .merge(floor_identity::http::public_router(identity.clone()))
        // The console's hosts (public: it reads them before sign-in).
        .merge(crate::settings::public_router(parts.settings))
        .merge(floor_devices::http::device_router(identity))
        // Paddle's webhook: signed with the notification secret instead of a token.
        .merge(crate::billing::http::public_router(parts.billing))
        // Meta's WhatsApp webhook: a verify token and an HMAC signature instead of a token.
        .merge(floor_notify::http::public_router(parts.notify.clone()))
        // Every change made through the API, whoever made it (auth hands the caller back).
        .layer(middleware::from_fn_with_state(
            db.clone(),
            floor_ops::audit::record,
        ))
        // `POST` here is the landing page's form; reading the requests moved with the rest.
        .route("/feature-requests", get(unknown.clone()))
        // Unknown API paths answer JSON, never the console's index.html.
        .fallback(unknown);

    // The MCP server calls the same API in-process, with the caller's token.
    let issuer_host = identity_root
        .issuer
        .split_once("://")
        .map(|(_, rest)| rest.split('/').next().unwrap_or(rest).to_owned());
    let mcp = floor_mcp::router(
        identity_root.clone(),
        Router::new().nest("/v1", v1.clone()),
        issuer_host
            .into_iter()
            .flat_map(|h| {
                let bare = h.split(':').next().unwrap_or(&h).to_owned();
                [h, bare]
            })
            .chain(["localhost".to_owned(), "127.0.0.1".to_owned()])
            // Super users' tokens work at the admin panel's address only, their AI tools' too.
            .chain(admin_host.as_ref().map(crate::hosts::AdminHost::host))
            .collect(),
    );

    // The console's assistant asks the default model (Anthropic's API or an OpenAI-compatible
    // one, by its name), whose reads (and the changes the operator approves) are calls to the
    // same API with the operator's token.
    let assistant = floor_mcp::assistant::router(
        identity_root.clone(),
        Router::new().nest("/v1", v1.clone()),
        floor_mcp::assistant::AssistantConfig {
            anthropic: floor_mcp::assistant::Endpoint {
                api_key: ai.anthropic.api_key.clone(),
                base_url: ai.anthropic.base_url.clone(),
            },
            openai: floor_mcp::assistant::Endpoint {
                api_key: ai.openai.api_key.clone(),
                base_url: ai.openai.base_url.clone(),
            },
            model: ai.default_model.clone(),
            fallbacks: ai.fallbacks,
            max_tokens: ai.assistant_max_tokens,
        },
    );

    // Root routers that change things (registering clients, revoking tokens, publishing
    // packages) are audited like the API.
    let audited = || middleware::from_fn_with_state(db.clone(), floor_ops::audit::record_root);
    let router = Router::new()
        // OIDC discovery, JWKS and /oauth/* live at the root, where products expect them.
        .merge(floor_identity::oidc::router(identity_root.clone()).layer(audited()))
        // OAuth metadata and registration for AI tools, and the MCP server they sign in to.
        .merge(floor_identity::oauth::router(identity_root).layer(audited()))
        .merge(mcp)
        .merge(assistant)
        // MQTT over WebSocket, where EMQX served it (devices behind HTTPS-only proxies).
        .merge(floor_realtime::mqtt_ws::router(parts.realtime.clone()))
        // The floor CLI's releases and installers (public downloads); publishes and yanks go in
        // the audit log like the API's changes.
        .merge(floor_packages::http::registries(parts.packages).layer(audited()))
        // Each project's auth API, for its own apps (the publishable key names the project).
        .merge(floor_auth::http::router(parts.auth.clone()))
        .route("/healthz", get(healthz))
        .route("/readyz", get(readyz).with_state(db))
        .nest("/v1", v1)
        .route_layer(middleware::from_fn(telemetry::track_http));
    // MCP and the assistant speak their own protocols, but answer refusals in JSON as well.
    let router = router.layer(middleware::map_response(floor_core::json_refusals));

    // The console is a single-page app: unknown paths get index.html so client-side routes
    // (e.g. /projects/sl) survive a reload.
    let router = match parts.console_dir {
        Some(dir) => {
            let index = dir.join("index.html");
            if index.is_file() {
                tracing::info!(dir = %dir.display(), "serving console");
            } else {
                tracing::warn!(
                    path = %index.display(),
                    "server.console_dir has no index.html; build the console (bun run build)"
                );
            }
            // The console's pages may run only its own scripts, and can't be framed: even if
            // something slipped a link or script into one, it couldn't run or be clickjacked.
            let console = ServiceBuilder::new()
                .layer(SetResponseHeaderLayer::overriding(
                    header::CONTENT_SECURITY_POLICY,
                    HeaderValue::from_static(CONSOLE_CSP),
                ))
                .layer(SetResponseHeaderLayer::overriding(
                    header::X_FRAME_OPTIONS,
                    HeaderValue::from_static("DENY"),
                ))
                .layer(SetResponseHeaderLayer::overriding(
                    header::REFERRER_POLICY,
                    HeaderValue::from_static("no-referrer"),
                ))
                .service(ServeDir::new(dir).fallback(ServeFile::new(index)));
            router.fallback_service(console)
        }
        None => router,
    };
    // A deployed site's hostname is answered before anything else sees the request.
    let router = router.layer(middleware::from_fn_with_state(
        parts.deploys,
        floor_deploys::sites::serve,
    ));
    // Except what Floor itself answers on a project's hostname, for its devices.
    let router = router.layer(middleware::from_fn_with_state(
        own_hosts,
        crate::hosts::at_project_address,
    ));
    // Before that, the admin panel's address and the app's are told apart.
    let router = match admin_host {
        Some(admin) => router.layer(middleware::from_fn_with_state(
            admin,
            crate::hosts::keep_apart,
        )),
        None => router,
    };

    let cors_origins = parts.cors_origins.clone();
    let router = router.layer(
            ServiceBuilder::new()
                .layer(SetSensitiveRequestHeadersLayer::new([AUTHORIZATION]))
                .layer(SetRequestIdLayer::new(REQUEST_ID, MakeRequestUuid))
                .layer(TraceLayer::new_for_http().make_span_with(
                    |req: &axum::http::Request<_>| {
                        let request_id = req
                            .headers()
                            .get(REQUEST_ID)
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("-");
                        // The path only: query strings can carry tokens (`?access_token=`).
                        tracing::info_span!("http", method = %req.method(), path = %req.uri().path(), %request_id)
                    },
                ))
                .layer(PropagateRequestIdLayer::new(REQUEST_ID))
                .layer(CatchPanicLayer::new())
                .layer(middleware::from_fn_with_state(request_timeout, time_limit))
                .layer(middleware::from_fn(client_address))
                // Extractors read at most this; a route can allow more (deploy uploads).
                .layer(axum::extract::DefaultBodyLimit::max(MAX_BODY_BYTES)),
        );
    cross_origin(router, &cors_origins)
}

/// Lets browsers on `origins` (`server.cors_origins`) call the API from their own pages, and
/// browsers anywhere call what's [`open_to_any_origin`]. Outermost, so a preflight is answered
/// before auth sees it. Tokens go in the Authorization header, never cookies, so credentials
/// aren't allowed.
fn cross_origin(router: Router, origins: &[String]) -> Router {
    let origins: Vec<HeaderValue> = origins
        .iter()
        .filter_map(|o| HeaderValue::from_str(o).ok())
        .collect();
    let cors = tower_http::cors::CorsLayer::new()
        .allow_origin(tower_http::cors::AllowOrigin::predicate(
            move |origin: &HeaderValue, parts: &axum::http::request::Parts| {
                origins.contains(origin) || open_to_any_origin(parts.uri.path())
            },
        ))
        .allow_methods(tower_http::cors::Any)
        .allow_headers([
            AUTHORIZATION,
            header::CONTENT_TYPE,
            HeaderName::from_static("x-request-id"),
        ])
        .expose_headers([
            HeaderName::from_static("x-request-id"),
            HeaderName::from_static("x-floor-expires-at"),
            header::RETRY_AFTER,
        ])
        .max_age(Duration::from_secs(3600));
    // The layer answers every preflight it sees, also with a refusal, so the routers that
    // decide for themselves have to be asked without it.
    let with = router.clone().layer(cors);
    Router::new().fallback_service(tower::service_fn(move |req: axum::extract::Request| {
        if decides_its_own_origins(req.uri().path()) {
            router.clone().oneshot(req)
        } else {
            with.clone().oneshot(req)
        }
    }))
}

/// Routers with a CORS layer of their own: a project's auth API takes any origin (its
/// publishable key is public, and every product has a site of its own), and sign-in with Floor
/// takes the origins its clients registered.
fn decides_its_own_origins(path: &str) -> bool {
    ["/auth/v1/", "/oauth/", "/.well-known/"]
        .iter()
        .any(|p| path.starts_with(p))
}

/// Public routes any website may call from a browser: asking for early access, asking for a
/// feature, and a product's live updates, which its own signed-in users stream with their token.
fn open_to_any_origin(path: &str) -> bool {
    matches!(
        path,
        "/v1/early-access" | "/v1/early-access/status" | "/v1/feature-requests"
    ) || (path.starts_with("/v1/projects/") && path.ends_with("/realtime/sse"))
}

/// Who the client is. The gateway (on this machine) says so in `X-Real-IP`; anyone else
/// connecting straight to floord (an app container on the same network) is who its socket
/// says, whatever headers it wrote: sign-in limits and the audit log go by this.
async fn client_address(
    mut req: axum::extract::Request,
    next: middleware::Next,
) -> axum::response::Response {
    let peer = req
        .extensions()
        .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
        .map(|c| c.0);
    if let Some(peer) = peer
        && !peer.ip().is_loopback()
    {
        let headers = req.headers_mut();
        headers.remove("x-forwarded-for");
        headers.remove("forwarded");
        if let Ok(v) = HeaderValue::from_str(&peer.ip().to_string()) {
            headers.insert("x-real-ip", v);
        }
    }
    next.run(req).await
}

/// Hosted models can think for minutes: chat gets longer than the usual request time.
const AI_CHAT_TIMEOUT: Duration = Duration::from_secs(180);
/// Site uploads, and removing a pull request's previews.
const DEPLOY_TIMEOUT: Duration = Duration::from_secs(900);

/// Answer 408 when a request takes longer than its limit (to start its response).
async fn time_limit(
    State(limit): State<Duration>,
    req: axum::extract::Request,
    next: middleware::Next,
) -> axum::response::Response {
    let path = req.uri().path();
    let limit = if path.ends_with("/ai/chat") {
        limit.max(AI_CHAT_TIMEOUT)
    } else if (path.contains("/deployments/") && path.ends_with("/site"))
        || (path.ends_with("/bundles") && req.method() == axum::http::Method::POST)
        || (path.contains("/previews/") && req.method() == axum::http::Method::DELETE)
    {
        // A site of 200 MB is read, unpacked and stored before the answer, and a .floor file of
        // up to 2 GB is received; removing previews
        // waits for any of them going live. Cut short, either would leave things half done.
        limit.max(DEPLOY_TIMEOUT)
    } else if floor_core::patience::waits_for_a_device(path) {
        limit.max(floor_core::patience::DEVICE_TIMEOUT)
    } else {
        limit
    };
    match tokio::time::timeout(limit, next.run(req)).await {
        Ok(res) => res,
        Err(_) => StatusCode::REQUEST_TIMEOUT.into_response(),
    }
}

/// Liveness: the process is up and serving.
async fn healthz() -> Json<Health> {
    Json(Health {
        status: HealthStatus::Ok,
        version: VERSION.into(),
        checks: vec![],
    })
}

/// Readiness: dependencies are reachable. Load balancers and `floor status` use this.
async fn readyz(State(db): State<PgPool>) -> impl IntoResponse {
    let postgres = match tokio::time::timeout(
        Duration::from_secs(2),
        sqlx::query_scalar::<_, i32>("SELECT 1").fetch_one(&db),
    )
    .await
    {
        Ok(Ok(_)) => HealthCheck {
            name: "postgres".into(),
            ok: true,
            detail: None,
        },
        Ok(Err(e)) => HealthCheck {
            name: "postgres".into(),
            ok: false,
            // Anyone can read /readyz: the detail goes to the log, not to them.
            detail: {
                tracing::warn!(error = %e, "readiness: postgres");
                Some("unreachable".into())
            },
        },
        Err(_) => HealthCheck {
            name: "postgres".into(),
            ok: false,
            detail: Some("timed out after 2s".into()),
        },
    };
    let ok = postgres.ok;
    let body = Health {
        status: if ok {
            HealthStatus::Ok
        } else {
            HealthStatus::Degraded
        },
        version: VERSION.into(),
        checks: vec![postgres],
    };
    let status = if ok {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    (status, Json(body))
}

/// Serve the API until SIGTERM / Ctrl-C (or a listener fails). Then the listeners stop taking
/// connections, `stopping` runs (floord closes the MQTT broker's connections and writes what's
/// waiting), and open requests drain for what's left of `shutdown_grace`. The broker goes
/// first so devices on MQTT over WebSocket don't hold the drain open until the grace runs out
/// and systemd's stop timeout cuts the last writes short.
pub async fn serve(
    cfg: &ServerConfig,
    app: Router,
    gateway: GatewayState,
    stopping: impl Future<Output = ()>,
) -> anyhow::Result<()> {
    let (stop_tx, stop_rx) = watch::channel(false);

    let api_listener = TcpListener::bind(cfg.listen).await?;
    tracing::info!(addr = %cfg.listen, "api listening");
    let mut tasks = tokio::task::JoinSet::new();
    tasks.spawn(run(api_listener, app, stop_rx.clone()));
    // The gateway binds its own listeners (80/443/8883) and stops with the rest.
    tasks.spawn(gateway.serve(stop_rx.clone()));

    let outcome = tokio::select! {
        () = shutdown_signal() => {
            tracing::info!("shutdown signal received, draining");
            Ok(())
        }
        Some(res) = tasks.join_next() => {
            // A listener exited on its own: that is a failure, take the process down.
            Err(match res {
                Ok(Ok(())) => anyhow::anyhow!("a listener stopped unexpectedly"),
                Ok(Err(e)) => e,
                Err(e) => e.into(),
            })
        }
    };
    let _ = stop_tx.send(true);
    let started = tokio::time::Instant::now();
    stopping.await;

    let drain = async {
        while let Some(res) = tasks.join_next().await {
            res??;
        }
        anyhow::Ok(())
    };
    let left = cfg.shutdown_grace.saturating_sub(started.elapsed());
    match tokio::time::timeout(left, drain).await {
        Ok(res) => res?,
        Err(_) => tracing::warn!(grace = ?cfg.shutdown_grace, "drain timed out, exiting"),
    }
    outcome?;
    tracing::info!("stopped");
    Ok(())
}

async fn run(
    listener: TcpListener,
    app: Router,
    mut stop: watch::Receiver<bool>,
) -> anyhow::Result<()> {
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(async move {
        let _ = stop.wait_for(|stopped| *stopped).await;
    })
    .await?;
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Method, Request};
    use tower_http::cors::{Any, CorsLayer};

    use super::*;

    /// Cloudflare serves the console with headers of its own (docs/cloudflare.md): the same ones.
    #[test]
    fn cloudflare_sends_the_consoles_policy_too() {
        let headers = include_str!("../../../deploy/cloudflare/console/_headers");
        let line = format!("  Content-Security-Policy: {CONSOLE_CSP}");
        assert!(headers.lines().any(|l| l == line), "{line}");
    }

    #[tokio::test]
    async fn a_products_site_can_call_what_is_for_it() {
        // The auth API as floor-auth mounts it: any origin, and the publishable key's header.
        let auth = Router::new()
            .route("/auth/v1/{project}/signup", get(|| async { "ok" }))
            .layer(
                CorsLayer::new()
                    .allow_origin(Any)
                    .allow_headers([HeaderName::from_static("apikey")]),
            );
        let app = cross_origin(
            Router::new()
                .merge(auth)
                .route("/v1/projects", get(|| async { "ok" }))
                .route("/v1/projects/{slug}/realtime/sse", get(|| async { "ok" })),
            &["https://dash.example.com".to_owned()],
        );
        let allowed = async |method: Method, path: &str, origin: &str| {
            let req = Request::builder()
                .method(method)
                .uri(path)
                .header(header::ORIGIN, origin)
                .header(header::ACCESS_CONTROL_REQUEST_METHOD, "GET")
                .header(header::ACCESS_CONTROL_REQUEST_HEADERS, "apikey")
                .body(Body::empty())
                .unwrap();
            let res = app.clone().oneshot(req).await.unwrap();
            let of = |name: HeaderName| {
                let v = res.headers().get(name)?;
                v.to_str().ok().map(str::to_owned)
            };
            (
                of(header::ACCESS_CONTROL_ALLOW_ORIGIN),
                of(header::ACCESS_CONTROL_ALLOW_HEADERS),
            )
        };
        let (shop, dash) = ("https://shop.example.org", "https://dash.example.com");
        for method in [Method::OPTIONS, Method::GET] {
            // The auth API's own rules reach the browser, whoever's site it is.
            let (origin, headers) = allowed(method.clone(), "/auth/v1/shop/signup", shop).await;
            assert_eq!(origin.as_deref(), Some("*"), "{method}");
            if method == Method::OPTIONS {
                assert_eq!(headers.as_deref(), Some("apikey"));
            }
            // Live updates too; the rest of the API only from the configured origins.
            let live = "/v1/projects/shop/realtime/sse";
            let (origin, _) = allowed(method.clone(), live, shop).await;
            assert_eq!(origin.as_deref(), Some(shop), "{method}");
            let (origin, _) = allowed(method.clone(), "/v1/projects", shop).await;
            assert_eq!(origin, None, "{method}");
            let (origin, _) = allowed(method.clone(), "/v1/projects", dash).await;
            assert_eq!(origin.as_deref(), Some(dash), "{method}");
        }
    }
}
