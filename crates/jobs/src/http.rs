//! Jobs routes, mounted by floord under `/v1`.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use floor::api::{
    Claim, ClaimedJob, CronEntry, CronOverview, Enqueue, Enqueued, FailJob, Job, Lease, PutCron,
    QueueStats,
};
use floor_core::Result;
use serde::Deserialize;
use uuid::Uuid;

use crate::{JobsState, cron, queues};

/// Operator routes; floord wraps them in `require_operator`.
pub fn operator_router(state: JobsState) -> Router {
    Router::new()
        .route("/queues", get(all_queues))
        .route("/cron", get(cron_overview))
        .with_state(state)
}

/// Routes a project's own backend (its workers) may call too; floord wraps them in
/// `require_project_caller`.
pub fn project_router(state: JobsState) -> Router {
    Router::new()
        .route("/projects/{slug}/queues", get(project_queues))
        .route(
            "/projects/{slug}/queues/{queue}/jobs",
            get(list_jobs).post(enqueue),
        )
        .route("/projects/{slug}/queues/{queue}/claim", post(claim))
        .route(
            "/projects/{slug}/jobs/{id}",
            get(get_job).delete(delete_job),
        )
        .route("/projects/{slug}/jobs/{id}/complete", post(complete))
        .route("/projects/{slug}/jobs/{id}/fail", post(fail))
        .route("/projects/{slug}/jobs/{id}/extend", post(extend))
        .route("/projects/{slug}/jobs/{id}/retry", post(retry))
        .route("/projects/{slug}/cron", get(project_cron))
        .route(
            "/projects/{slug}/cron/{name}",
            get(get_cron).put(put_cron).delete(delete_cron),
        )
        .route("/projects/{slug}/cron/{name}/run", post(run_cron))
        .with_state(state)
}

async fn all_queues(State(s): State<JobsState>) -> Result<Json<Vec<QueueStats>>> {
    Ok(Json(queues::stats(&s, None).await?))
}

async fn cron_overview(State(s): State<JobsState>) -> Result<Json<CronOverview>> {
    Ok(Json(cron::overview(&s).await?))
}

async fn project_queues(
    State(s): State<JobsState>,
    Path(slug): Path<String>,
) -> Result<Json<Vec<QueueStats>>> {
    floor_core::projects::id_for_slug(&s.db, &slug).await?;
    Ok(Json(queues::stats(&s, Some(&slug)).await?))
}

#[derive(Debug, Deserialize)]
struct ListParams {
    state: Option<String>,
    limit: Option<i64>,
}

async fn list_jobs(
    State(s): State<JobsState>,
    Path((slug, queue)): Path<(String, String)>,
    Query(q): Query<ListParams>,
) -> Result<Json<Vec<Job>>> {
    Ok(Json(
        queues::list(&s, &slug, &queue, q.state.as_deref(), q.limit).await?,
    ))
}

async fn enqueue(
    State(s): State<JobsState>,
    Path((slug, queue)): Path<(String, String)>,
    Json(body): Json<Enqueue>,
) -> Result<(StatusCode, Json<Enqueued>)> {
    let e = queues::enqueue(&s, &slug, &queue, body).await?;
    let status = if e.created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(e)))
}

async fn claim(
    State(s): State<JobsState>,
    Path((slug, queue)): Path<(String, String)>,
    Json(body): Json<Claim>,
) -> Result<Json<Vec<ClaimedJob>>> {
    Ok(Json(queues::claim(&s, &slug, &queue, body).await?))
}

async fn get_job(
    State(s): State<JobsState>,
    Path((slug, id)): Path<(String, Uuid)>,
) -> Result<Json<Job>> {
    Ok(Json(queues::get(&s, &slug, id).await?))
}

async fn delete_job(
    State(s): State<JobsState>,
    Path((slug, id)): Path<(String, Uuid)>,
) -> Result<StatusCode> {
    queues::delete(&s, &slug, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn complete(
    State(s): State<JobsState>,
    Path((slug, id)): Path<(String, Uuid)>,
    Json(body): Json<Lease>,
) -> Result<Json<Job>> {
    Ok(Json(queues::complete(&s, &slug, id, body).await?))
}

async fn fail(
    State(s): State<JobsState>,
    Path((slug, id)): Path<(String, Uuid)>,
    Json(body): Json<FailJob>,
) -> Result<Json<Job>> {
    Ok(Json(queues::fail(&s, &slug, id, body).await?))
}

async fn extend(
    State(s): State<JobsState>,
    Path((slug, id)): Path<(String, Uuid)>,
    Json(body): Json<Lease>,
) -> Result<Json<Job>> {
    Ok(Json(queues::extend(&s, &slug, id, body).await?))
}

async fn retry(
    State(s): State<JobsState>,
    Path((slug, id)): Path<(String, Uuid)>,
) -> Result<Json<Job>> {
    Ok(Json(queues::retry(&s, &slug, id).await?))
}

async fn project_cron(
    State(s): State<JobsState>,
    Path(slug): Path<String>,
) -> Result<Json<Vec<CronEntry>>> {
    Ok(Json(cron::list(&s, Some(&slug)).await?))
}

async fn get_cron(
    State(s): State<JobsState>,
    Path((slug, name)): Path<(String, String)>,
) -> Result<Json<CronEntry>> {
    Ok(Json(cron::get(&s, &slug, &name).await?))
}

async fn put_cron(
    State(s): State<JobsState>,
    Path((slug, name)): Path<(String, String)>,
    Json(body): Json<PutCron>,
) -> Result<Json<CronEntry>> {
    Ok(Json(cron::put(&s, &slug, &name, body).await?))
}

async fn delete_cron(
    State(s): State<JobsState>,
    Path((slug, name)): Path<(String, String)>,
) -> Result<StatusCode> {
    cron::delete(&s, &slug, &name).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn run_cron(
    State(s): State<JobsState>,
    Path((slug, name)): Path<(String, String)>,
) -> Result<(StatusCode, Json<Enqueued>)> {
    Ok((
        StatusCode::CREATED,
        Json(cron::run_now(&s, &slug, &name).await?),
    ))
}
