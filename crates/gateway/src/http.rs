//! Gateway routes, mounted by floord under `/v1` for operators.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use floor::api::{
    AddDomain, Certificate, CreateRoute, DomainCheck, GatewayDomains, GatewayOverview,
    GatewayRequest, GatewayRoute, ProjectDomain, ProjectDomains, RouteKind, RouteTraffic,
    UpdateRoute,
};
use floor_core::{AuditNote, Error, Result};
use floor_identity::Principal;
use floor_identity::team::is_owner;
use serde::Deserialize;
use uuid::Uuid;

use crate::{GatewayState, certs, domains, own, routes, traffic};

/// Operator routes; floord wraps them in `require_operator`.
pub fn admin_router(state: GatewayState) -> Router {
    Router::new()
        .route("/domains", get(overview))
        .route("/domains/routes", get(list).post(create))
        .route(
            "/domains/routes/{id}",
            get(get_one).patch(update).delete(delete),
        )
        .route("/domains/certificates", get(certificates))
        .route(
            "/domains/certificates/{hostname}/renew",
            post(renew_certificate),
        )
        .route("/domains/addresses", get(domain_list))
        .route("/domains/addresses/{hostname}/check", post(check_domain))
        .route("/domains/requests", get(requests))
        .route("/domains/traffic", get(traffic_series))
        .with_state(state)
}

/// A project's own domains: its team's people look and check, its owners add and remove. Mounted
/// with the routes that need someone signed in.
pub fn project_router(state: GatewayState) -> Router {
    Router::new()
        .route(
            "/projects/{slug}/domains",
            get(own_domains).post(add_own_domain),
        )
        .route(
            "/projects/{slug}/domains/{hostname}",
            axum::routing::delete(remove_own_domain),
        )
        .route(
            "/projects/{slug}/domains/{hostname}/check",
            post(check_own_domain),
        )
        .with_state(state)
}

async fn own_domains(
    State(s): State<GatewayState>,
    Path(slug): Path<String>,
    Extension(who): Extension<Principal>,
) -> Result<Json<ProjectDomains>> {
    let mut list = own::list(&s, &slug).await?;
    list.may_change = is_owner(&s.db, &who).await?;
    Ok(Json(list))
}

async fn owners_only(s: &GatewayState, who: &Principal) -> Result<()> {
    if is_owner(&s.db, who).await? {
        Ok(())
    } else {
        Err(Error::forbidden(
            "only the team's owners add and remove a project's domains; ask one of them",
        ))
    }
}

async fn add_own_domain(
    State(s): State<GatewayState>,
    Path(slug): Path<String>,
    Extension(who): Extension<Principal>,
    Json(input): Json<AddDomain>,
) -> Result<(StatusCode, Extension<AuditNote>, Json<ProjectDomain>)> {
    owners_only(&s, &who).await?;
    // Floor's admins answer for what they add; a customer proves it.
    let vouched = !matches!(who, Principal::Member { .. });
    let domain = own::add(&s, &slug, &input.hostname, &who.actor(), vouched).await?;
    let note = AuditNote::target(&domain.hostname);
    Ok((StatusCode::CREATED, Extension(note), Json(domain)))
}

async fn check_own_domain(
    State(s): State<GatewayState>,
    Path((slug, hostname)): Path<(String, String)>,
) -> Result<Json<ProjectDomain>> {
    Ok(Json(own::check_now(&s, &slug, &hostname).await?))
}

async fn remove_own_domain(
    State(s): State<GatewayState>,
    Path((slug, hostname)): Path<(String, String)>,
    Extension(who): Extension<Principal>,
) -> Result<StatusCode> {
    owners_only(&s, &who).await?;
    own::remove(&s, &slug, &hostname).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn overview(State(s): State<GatewayState>) -> Result<Json<GatewayOverview>> {
    Ok(Json(s.overview().await?))
}

#[derive(Debug, Deserialize)]
struct ListParams {
    project: Option<String>,
}

async fn list(
    State(s): State<GatewayState>,
    Query(p): Query<ListParams>,
) -> Result<Json<Vec<GatewayRoute>>> {
    Ok(Json(routes::list(&s, p.project.as_deref()).await?))
}

async fn create(
    State(s): State<GatewayState>,
    Json(input): Json<CreateRoute>,
) -> Result<(StatusCode, Json<GatewayRoute>)> {
    if input.kind == RouteKind::Functions {
        return Err(Error::invalid(
            "deploying a project's functions makes their route",
        ));
    }
    Ok((StatusCode::CREATED, Json(routes::create(&s, input).await?)))
}

async fn get_one(
    State(s): State<GatewayState>,
    Path(id): Path<Uuid>,
) -> Result<Json<GatewayRoute>> {
    Ok(Json(routes::get(&s, id).await?))
}

async fn update(
    State(s): State<GatewayState>,
    Path(id): Path<Uuid>,
    Json(input): Json<UpdateRoute>,
) -> Result<Json<GatewayRoute>> {
    Ok(Json(routes::update(&s, id, input).await?))
}

async fn delete(State(s): State<GatewayState>, Path(id): Path<Uuid>) -> Result<StatusCode> {
    routes::delete(&s, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn certificates(State(s): State<GatewayState>) -> Result<Json<Vec<Certificate>>> {
    Ok(Json(certs::list(&s).await?))
}

async fn renew_certificate(
    State(s): State<GatewayState>,
    Path(hostname): Path<String>,
) -> Result<StatusCode> {
    certs::renew(&s, &hostname.to_ascii_lowercase()).await?;
    Ok(StatusCode::ACCEPTED)
}

/// Each address's DNS: connected, or which records to add.
async fn domain_list(State(s): State<GatewayState>) -> Result<Json<GatewayDomains>> {
    Ok(Json(domains::list(&s).await?))
}

/// Look an address up again now; requests its certificate once it points here.
async fn check_domain(
    State(s): State<GatewayState>,
    Path(hostname): Path<String>,
) -> Result<Json<DomainCheck>> {
    Ok(Json(domains::check_now(&s, &hostname).await?))
}

#[derive(Debug, Deserialize)]
struct RequestParams {
    host: Option<String>,
    project: Option<String>,
    #[serde(default)]
    errors: bool,
    limit: Option<usize>,
}

async fn requests(
    State(s): State<GatewayState>,
    Query(p): Query<RequestParams>,
) -> Json<Vec<GatewayRequest>> {
    Json(s.recent_requests(
        p.host.as_deref(),
        p.project.as_deref(),
        p.errors,
        p.limit.unwrap_or(200).min(1000),
    ))
}

#[derive(Debug, Deserialize)]
struct TrafficParams {
    hours: Option<i64>,
    project: Option<String>,
}

/// Up to 3 hours in minutes, up to a day in 15-minute buckets, then hourly (14 days at most).
async fn traffic_series(
    State(s): State<GatewayState>,
    Query(p): Query<TrafficParams>,
) -> Result<Json<Vec<RouteTraffic>>> {
    let hours = p.hours.unwrap_or(24).clamp(1, 24 * 14);
    let bucket = if hours <= 3 {
        1
    } else if hours <= 24 {
        15
    } else {
        60
    };
    Ok(Json(
        traffic::series(&s.db, hours, bucket, p.project.as_deref()).await?,
    ))
}
