//! Webhook routes, mounted by floord under `/v1`.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use floor::api::{
    CreateWebhook, UpdateWebhook, WebhookDelivery, WebhookDeliveryDetail, WebhookEndpoint,
    WebhookSecret,
};
use floor_core::Result;
use floor_identity::Principal;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{WebhooksState, deliver, endpoints};

/// Operator routes across projects; floord wraps them in `require_operator`.
pub fn operator_router(state: WebhooksState) -> Router {
    Router::new()
        .route("/webhooks", get(all_endpoints))
        .route("/webhooks/deliveries", get(all_deliveries))
        .route(
            "/webhooks/deliveries/redeliver-failed",
            post(all_redeliver_failed),
        )
        .with_state(state)
}

/// Routes a project's own backend may call too; floord wraps them in `require_project_caller`.
pub fn project_router(state: WebhooksState) -> Router {
    Router::new()
        .route("/projects/{slug}/webhooks", get(list).post(create))
        .route(
            "/projects/{slug}/webhooks/{id}",
            get(get_one).patch(update).delete(delete),
        )
        .route("/projects/{slug}/webhooks/{id}/secret", post(rotate))
        .route("/projects/{slug}/webhooks/{id}/test", post(test))
        .route("/projects/{slug}/webhook-deliveries", get(deliveries))
        .route(
            "/projects/{slug}/webhook-deliveries/redeliver-failed",
            post(redeliver_failed),
        )
        .route("/projects/{slug}/webhook-deliveries/{id}", get(delivery))
        .route(
            "/projects/{slug}/webhook-deliveries/{id}/redeliver",
            post(redeliver),
        )
        .with_state(state)
}

#[derive(Debug, Deserialize)]
struct LogParams {
    status: Option<String>,
    project: Option<String>,
    endpoint: Option<Uuid>,
    before: Option<Uuid>,
    limit: Option<i64>,
}

impl LogParams {
    fn filter(&self) -> deliver::Filter<'_> {
        deliver::Filter {
            status: self.status.as_deref(),
            endpoint: self.endpoint,
            before: self.before,
            limit: self.limit,
        }
    }
}

#[derive(Debug, Serialize)]
struct Requeued {
    requeued: u64,
}

#[derive(Debug, Serialize)]
struct TestSent {
    delivery: Uuid,
}

async fn all_endpoints(State(s): State<WebhooksState>) -> Result<Json<Vec<WebhookEndpoint>>> {
    Ok(Json(endpoints::list(&s, None).await?))
}

async fn all_deliveries(
    State(s): State<WebhooksState>,
    Query(q): Query<LogParams>,
) -> Result<Json<Vec<WebhookDelivery>>> {
    Ok(Json(
        deliver::list(&s, q.project.as_deref(), q.filter()).await?,
    ))
}

async fn all_redeliver_failed(
    State(s): State<WebhooksState>,
    Query(q): Query<LogParams>,
) -> Result<Json<Requeued>> {
    Ok(Json(Requeued {
        requeued: deliver::redeliver_failed(&s, q.project.as_deref()).await?,
    }))
}

async fn list(
    State(s): State<WebhooksState>,
    Path(slug): Path<String>,
) -> Result<Json<Vec<WebhookEndpoint>>> {
    Ok(Json(endpoints::list(&s, Some(&slug)).await?))
}

async fn create(
    State(s): State<WebhooksState>,
    Extension(p): Extension<Principal>,
    Path(slug): Path<String>,
    Json(body): Json<CreateWebhook>,
) -> Result<(StatusCode, Json<WebhookSecret>)> {
    Ok((
        StatusCode::CREATED,
        Json(endpoints::create(&s, &slug, body, &p.actor()).await?),
    ))
}

async fn get_one(
    State(s): State<WebhooksState>,
    Path((slug, id)): Path<(String, Uuid)>,
) -> Result<Json<WebhookEndpoint>> {
    Ok(Json(endpoints::get(&s, &slug, id).await?))
}

async fn update(
    State(s): State<WebhooksState>,
    Path((slug, id)): Path<(String, Uuid)>,
    Json(body): Json<UpdateWebhook>,
) -> Result<Json<WebhookEndpoint>> {
    Ok(Json(endpoints::update(&s, &slug, id, body).await?))
}

async fn delete(
    State(s): State<WebhooksState>,
    Extension(p): Extension<Principal>,
    Path((slug, id)): Path<(String, Uuid)>,
) -> Result<StatusCode> {
    endpoints::delete(&s, &slug, id).await?;
    tracing::info!(project = %slug, endpoint = %id, actor = %p.actor(), "webhook endpoint removed");
    Ok(StatusCode::NO_CONTENT)
}

async fn rotate(
    State(s): State<WebhooksState>,
    Extension(p): Extension<Principal>,
    Path((slug, id)): Path<(String, Uuid)>,
) -> Result<Json<WebhookSecret>> {
    Ok(Json(endpoints::rotate(&s, &slug, id, &p.actor()).await?))
}

async fn test(
    State(s): State<WebhooksState>,
    Extension(p): Extension<Principal>,
    Path((slug, id)): Path<(String, Uuid)>,
) -> Result<(StatusCode, Json<TestSent>)> {
    Ok((
        StatusCode::ACCEPTED,
        Json(TestSent {
            delivery: deliver::test(&s, &slug, id, &p.actor()).await?,
        }),
    ))
}

async fn deliveries(
    State(s): State<WebhooksState>,
    Path(slug): Path<String>,
    Query(q): Query<LogParams>,
) -> Result<Json<Vec<WebhookDelivery>>> {
    floor_core::projects::id_for_slug(&s.db, &slug).await?;
    Ok(Json(deliver::list(&s, Some(&slug), q.filter()).await?))
}

async fn delivery(
    State(s): State<WebhooksState>,
    Path((slug, id)): Path<(String, Uuid)>,
) -> Result<Json<WebhookDeliveryDetail>> {
    Ok(Json(deliver::detail(&s, Some(&slug), id).await?))
}

async fn redeliver(
    State(s): State<WebhooksState>,
    Path((slug, id)): Path<(String, Uuid)>,
) -> Result<(StatusCode, Json<Requeued>)> {
    let n = deliver::redeliver(&s, Some(&slug), &[id]).await?;
    if n == 0 {
        return Err(floor_core::Error::not_found(
            "no such delivery, or it is already queued",
        ));
    }
    Ok((StatusCode::ACCEPTED, Json(Requeued { requeued: n })))
}

async fn redeliver_failed(
    State(s): State<WebhooksState>,
    Path(slug): Path<String>,
) -> Result<Json<Requeued>> {
    floor_core::projects::id_for_slug(&s.db, &slug).await?;
    Ok(Json(Requeued {
        requeued: deliver::redeliver_failed(&s, Some(&slug)).await?,
    }))
}
