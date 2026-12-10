//! Feature requests, on Floor's own hosted service only (`[server] hosted`, like early access):
//! anyone asks from the landing page's form, and super admins triage them in the admin panel
//! (status and a note). A self-hosted Floor has no landing page to ask from, so neither route
//! is there.

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, patch, post};
use axum::{Extension, Json, Router};
use floor::api::{CreateFeatureRequest, FeatureRequest, FeatureRequests, SetFeatureRequest};
use floor_core::{Error, Result};
use serde::Deserialize;
use serde_json::{Value, json};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::auth::Principal;
use crate::early_access::super_admin;
use crate::http::throttle_address;
use crate::{IdentityState, validate};

/// Requests one email may send in the limiter's window.
const ASKS_PER_EMAIL: u32 = 10;
const STATUSES: [&str; 4] = ["new", "planned", "done", "declined"];

/// Anyone: the landing page's form.
pub fn public_router(state: IdentityState) -> Router {
    if !state.hosted {
        return Router::new();
    }
    Router::new()
        .route("/feature-requests", post(ask))
        .with_state(state)
}

/// Super admins: the requests and their triage.
pub fn operator_router(state: IdentityState) -> Router {
    if !state.hosted {
        return Router::new();
    }
    Router::new()
        .route("/feature-requests", get(list))
        .route("/feature-requests/{id}", patch(triage))
        .with_state(state)
}

#[derive(Deserialize)]
struct Ask {
    title: String,
    #[serde(default)]
    detail: String,
    email: String,
    #[serde(default)]
    name: String,
    /// A field people don't see: only bots fill it in.
    #[serde(default)]
    website: String,
}

async fn ask(
    State(s): State<IdentityState>,
    headers: HeaderMap,
    Json(body): Json<Ask>,
) -> Result<(StatusCode, Json<Value>)> {
    let received = (StatusCode::ACCEPTED, Json(json!({ "received": true })));
    throttle_address(&s, &headers)?;
    if !body.website.trim().is_empty() {
        return Ok(received);
    }
    let email = validate::normalize_email(&body.email);
    validate::email(&email).map_err(|_| Error::invalid("enter your work email"))?;
    let title = body.title.trim();
    if title.is_empty() {
        return Err(Error::invalid("say what you'd like Floor to do"));
    }
    if title.chars().count() > 200 {
        return Err(Error::invalid("keep the title to 200 characters or fewer"));
    }
    let detail = body.detail.trim();
    if detail.chars().count() > 2000 {
        return Err(Error::invalid(
            "that's a lot to read; say it in 2,000 characters or fewer",
        ));
    }
    let name: String = body.name.trim().chars().take(100).collect();
    s.limiter
        .begin(&format!("feature:{email}"), ASKS_PER_EMAIL)?;

    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO ops.feature_requests (id, title, detail, email, name) VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(id)
    .bind(title)
    .bind(detail)
    .bind(&email)
    .bind(&name)
    .execute(&s.db)
    .await?;
    tracing::info!(request = %id, "feature requested");
    Ok(received)
}

/// A row as it comes back from the database; the API type is what clients see.
#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    title: String,
    detail: String,
    email: String,
    name: String,
    status: String,
    note: String,
    created_at: OffsetDateTime,
    updated_at: OffsetDateTime,
}

impl From<Row> for FeatureRequest {
    fn from(r: Row) -> Self {
        Self {
            id: r.id,
            title: r.title,
            detail: r.detail,
            email: r.email,
            name: r.name,
            status: r.status,
            note: r.note,
            created_at: r.created_at,
            updated_at: r.updated_at,
        }
    }
}

const COLUMNS: &str = "id, title, detail, email, name, status, note, created_at, updated_at";

#[derive(Deserialize)]
struct ListQuery {
    #[serde(default)]
    status: Option<String>,
}

async fn list(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    Query(q): Query<ListQuery>,
) -> Result<Json<FeatureRequests>> {
    super_admin(&p)?;
    let status = q.status.filter(|s| s != "all");
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT id, title, detail, email, name, status, note, created_at, updated_at
           FROM ops.feature_requests
          WHERE $1::text IS NULL OR status = $1
          ORDER BY created_at DESC
          LIMIT 500",
    )
    .bind(status)
    .fetch_all(&s.db)
    .await?;
    let (new, planned, done, declined): (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE status = 'new'),
                count(*) FILTER (WHERE status = 'planned'),
                count(*) FILTER (WHERE status = 'done'),
                count(*) FILTER (WHERE status = 'declined')
           FROM ops.feature_requests",
    )
    .fetch_one(&s.db)
    .await?;
    Ok(Json(FeatureRequests {
        new,
        planned,
        done,
        declined,
        requests: rows.into_iter().map(FeatureRequest::from).collect(),
    }))
}

async fn triage(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<Uuid>,
    Json(body): Json<SetFeatureRequest>,
) -> Result<Json<FeatureRequest>> {
    super_admin(&p)?;
    if !STATUSES.contains(&body.status.as_str()) {
        return Err(Error::invalid("status is new, planned, done or declined"));
    }
    let note: String = body.note.trim().chars().take(2000).collect();
    let row: Option<Row> = sqlx::query_as(
        "UPDATE ops.feature_requests SET status = $2, note = $3, updated_at = now()
          WHERE id = $1
          RETURNING id, title, detail, email, name, status, note, created_at, updated_at",
    )
    .bind(id)
    .bind(&body.status)
    .bind(&note)
    .fetch_optional(&s.db)
    .await?;
    row.map(|r| Json(r.into()))
        .ok_or_else(|| Error::not_found("feature request not found"))
}
