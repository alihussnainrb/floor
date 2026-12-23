//! Data routes, mounted by floord under `/v1`.

use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::header::CONTENT_TYPE;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use floor::api::{
    BackupRun, BackupStatus, BlobObject, BlobPage, BlobRule, BlobStore, Cache, CacheServer,
    CompleteMultipart, Connection, CreateDatabase, CreateMultipart, Database, DatabaseServer,
    DownloadUrlRequest, IngestRule, KvKey, KvNamespace, KvPage, KvPrefix, Multipart, MultipartRef,
    PutIngestRule, ReportDrill, RestoreDrill, SignParts, SignedParts, SignedUrl, StartBackup,
    TestIngest, UpdateDatabase, UploadUrlRequest, UploadedPart,
};
use floor_core::{Error, Result};
use floor_identity::Principal;
use serde::Deserialize;
use time::format_description::well_known::Rfc3339;

use crate::{DataState, backups, blob, caches, databases, ingest, kv};

/// The servers themselves, across projects: super users only (`/v1/admin`).
pub fn admin_router(state: DataState) -> Router {
    Router::new()
        .route("/databases", get(database_server))
        .route("/caches", get(cache_server))
        .route("/backups", get(backup_status).post(start_backup))
        .route("/backups/drills", post(report_drill))
        .route("/ingest", get(all_ingest))
        .route("/kv", get(kv_namespaces))
        .route("/blobs", get(blob_store))
        .route("/blobs/scan", post(blob_scan))
        .with_state(state)
}

/// Operator routes; floord wraps them in `require_operator`.
pub fn operator_router(state: DataState) -> Router {
    Router::new()
        .route(
            "/projects/{slug}/database",
            get(get_database)
                .post(create_database)
                .patch(update_database)
                .delete(delete_database),
        )
        .route(
            "/projects/{slug}/database/rotate-password",
            post(rotate_database_password),
        )
        .route(
            "/projects/{slug}/cache",
            get(get_cache).post(create_cache).delete(delete_cache),
        )
        .route(
            "/projects/{slug}/cache/rotate-password",
            post(rotate_cache_password),
        )
        .route(
            "/projects/{slug}/blob-rules",
            get(get_blob_rules).put(set_blob_rules),
        )
        // One project's part of the servers above, for its team: no other project's databases,
        // caches, keys or files, and none of the servers' load or totals.
        .route("/projects/{slug}/databases", get(project_database_server))
        .route("/projects/{slug}/caches", get(project_cache_server))
        .route("/projects/{slug}/kv-usage", get(project_kv_usage))
        .route("/projects/{slug}/kv-prefixes", get(project_kv_prefixes))
        .route("/projects/{slug}/blob-store", get(project_blob_store))
        // The console's SQL editor: one statement at a time, as the project's own role.
        .route("/projects/{slug}/sql/run", post(sql_run))
        .route("/projects/{slug}/sql/explain", post(sql_explain))
        .route("/projects/{slug}/sql/pending/{id}/commit", post(sql_commit))
        .route(
            "/projects/{slug}/sql/pending/{id}/rollback",
            post(sql_rollback),
        )
        .route("/projects/{slug}/sql/schema", get(sql_schema))
        .route("/projects/{slug}/sql/history", get(sql_history))
        .route(
            "/projects/{slug}/sql/queries",
            get(list_saved).post(create_saved),
        )
        .route(
            "/projects/{slug}/sql/queries/{id}",
            axum::routing::put(update_saved).delete(delete_saved),
        )
        .with_state(state)
}

async fn project_database_server(
    State(s): State<DataState>,
    Path(slug): Path<String>,
) -> Result<Json<DatabaseServer>> {
    floor_core::projects::id_for_slug(&s.db, &slug).await?;
    let mut server = databases::server(&s).await?;
    server.databases.retain(|d| d.project == slug);
    server.connections = None;
    server.max_connections = None;
    server.platform = None;
    server.error = server
        .error
        .map(|_| "Floor's database server isn't answering".into());
    Ok(Json(server))
}

async fn project_cache_server(
    State(s): State<DataState>,
    Path(slug): Path<String>,
) -> Result<Json<CacheServer>> {
    floor_core::projects::id_for_slug(&s.db, &slug).await?;
    let mut server = caches::server(&s).await?;
    server.caches.retain(|c| c.project == slug);
    server.used_memory_bytes = None;
    server.max_memory_bytes = None;
    server.clients = None;
    server.error = server
        .error
        .map(|_| "Floor's cache server isn't answering".into());
    Ok(Json(server))
}

async fn project_kv_usage(
    State(s): State<DataState>,
    Path(slug): Path<String>,
) -> Result<Json<Vec<KvNamespace>>> {
    floor_core::projects::id_for_slug(&s.db, &slug).await?;
    let mut all = kv::namespaces(&s).await?;
    all.retain(|n| n.project == slug);
    Ok(Json(all))
}

async fn project_kv_prefixes(
    State(s): State<DataState>,
    Path(slug): Path<String>,
) -> Result<Json<Vec<KvPrefix>>> {
    Ok(Json(kv::prefixes(&s, &slug).await?))
}

async fn project_blob_store(
    State(s): State<DataState>,
    Path(slug): Path<String>,
) -> Result<Json<BlobStore>> {
    floor_core::projects::id_for_slug(&s.db, &slug).await?;
    let mut store = blob::store_info(&s).await?;
    store.prefixes.retain(|p| p.project == slug);
    store.total_bytes = store.prefixes.first().and_then(|p| p.bytes);
    store.total_objects = store.prefixes.first().and_then(|p| p.objects);
    store.error = store
        .error
        .map(|_| "Floor's file storage isn't answering".into());
    Ok(Json(store))
}

/// Routes a project's own backend may call too; floord wraps them in `require_project_caller`.
pub fn project_router(state: DataState) -> Router {
    Router::new()
        .route(
            "/projects/{slug}/database/connection",
            get(database_connection),
        )
        .route("/projects/{slug}/cache/connection", get(cache_connection))
        .route("/projects/{slug}/ingest", get(project_ingest))
        .route(
            "/projects/{slug}/ingest/{name}",
            get(get_ingest).put(put_ingest).delete(delete_ingest),
        )
        .route("/projects/{slug}/ingest/{name}/test", post(test_ingest))
        .route("/projects/{slug}/kv", get(kv_list))
        .route(
            "/projects/{slug}/kv/{*key}",
            get(kv_get).put(kv_put).delete(kv_delete),
        )
        .route("/projects/{slug}/blobs", get(blob_list))
        .route("/projects/{slug}/blobs/upload-url", post(blob_upload_url))
        .route(
            "/projects/{slug}/blobs/download-url",
            post(blob_download_url),
        )
        .route(
            "/projects/{slug}/blobs/objects/{*key}",
            axum::routing::delete(blob_delete),
        )
        .route("/projects/{slug}/blobs/multipart", post(multipart_create))
        .route(
            "/projects/{slug}/blobs/multipart/sign",
            post(multipart_sign),
        )
        .route(
            "/projects/{slug}/blobs/multipart/parts",
            post(multipart_parts),
        )
        .route(
            "/projects/{slug}/blobs/multipart/complete",
            post(multipart_complete),
        )
        .route(
            "/projects/{slug}/blobs/multipart/abort",
            post(multipart_abort),
        )
        .with_state(state)
}

/// Deleting asks for the project slug again, so a stray request can't drop data.
#[derive(Debug, Deserialize)]
struct Confirm {
    confirm: Option<String>,
}

fn confirmed(slug: &str, c: &Confirm) -> Result<()> {
    if c.confirm.as_deref() == Some(slug) {
        Ok(())
    } else {
        Err(Error::invalid(format!(
            "this deletes data; repeat the project slug as ?confirm={slug}"
        )))
    }
}

async fn database_server(State(s): State<DataState>) -> Result<Json<DatabaseServer>> {
    Ok(Json(databases::server(&s).await?))
}

async fn get_database(
    State(s): State<DataState>,
    Path(slug): Path<String>,
) -> Result<Json<Database>> {
    Ok(Json(databases::get(&s, &slug).await?))
}

async fn create_database(
    State(s): State<DataState>,
    Extension(p): Extension<Principal>,
    Path(slug): Path<String>,
    Json(body): Json<CreateDatabase>,
) -> Result<(StatusCode, Json<Database>)> {
    Ok((
        StatusCode::CREATED,
        Json(databases::create(&s, &slug, body, &p.actor()).await?),
    ))
}

async fn update_database(
    State(s): State<DataState>,
    Path(slug): Path<String>,
    Json(body): Json<UpdateDatabase>,
) -> Result<Json<Database>> {
    Ok(Json(databases::update(&s, &slug, body).await?))
}

async fn delete_database(
    State(s): State<DataState>,
    Extension(p): Extension<Principal>,
    Path(slug): Path<String>,
    Query(c): Query<Confirm>,
) -> Result<StatusCode> {
    confirmed(&slug, &c)?;
    databases::delete(&s, &slug, &p.actor()).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn rotate_database_password(
    State(s): State<DataState>,
    Extension(p): Extension<Principal>,
    Path(slug): Path<String>,
) -> Result<Json<Connection>> {
    Ok(Json(
        databases::rotate_password(&s, &slug, &p.actor()).await?,
    ))
}

async fn database_connection(
    State(s): State<DataState>,
    Extension(p): Extension<Principal>,
    Path(slug): Path<String>,
) -> Result<Json<Connection>> {
    tracing::info!(project = %slug, actor = %p.actor(), "database connection revealed");
    Ok(Json(databases::reveal(&s, &slug).await?))
}

async fn cache_server(State(s): State<DataState>) -> Result<Json<CacheServer>> {
    Ok(Json(caches::server(&s).await?))
}

async fn get_cache(State(s): State<DataState>, Path(slug): Path<String>) -> Result<Json<Cache>> {
    Ok(Json(caches::get(&s, &slug).await?))
}

async fn create_cache(
    State(s): State<DataState>,
    Extension(p): Extension<Principal>,
    Path(slug): Path<String>,
) -> Result<(StatusCode, Json<Cache>)> {
    Ok((
        StatusCode::CREATED,
        Json(caches::create(&s, &slug, &p.actor()).await?),
    ))
}

async fn delete_cache(
    State(s): State<DataState>,
    Extension(p): Extension<Principal>,
    Path(slug): Path<String>,
    Query(c): Query<Confirm>,
) -> Result<StatusCode> {
    confirmed(&slug, &c)?;
    caches::delete(&s, &slug, &p.actor()).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn rotate_cache_password(
    State(s): State<DataState>,
    Extension(p): Extension<Principal>,
    Path(slug): Path<String>,
) -> Result<Json<Connection>> {
    Ok(Json(caches::rotate_password(&s, &slug, &p.actor()).await?))
}

async fn cache_connection(
    State(s): State<DataState>,
    Extension(p): Extension<Principal>,
    Path(slug): Path<String>,
) -> Result<Json<Connection>> {
    tracing::info!(project = %slug, actor = %p.actor(), "cache connection revealed");
    Ok(Json(caches::reveal(&s, &slug).await?))
}

// --- KV --------------------------------------------------------------------------------------

async fn kv_namespaces(State(s): State<DataState>) -> Result<Json<Vec<KvNamespace>>> {
    Ok(Json(kv::namespaces(&s).await?))
}

#[derive(Debug, Deserialize)]
struct PageParams {
    prefix: Option<String>,
    after: Option<String>,
    limit: Option<i64>,
}

async fn kv_list(
    State(s): State<DataState>,
    Path(slug): Path<String>,
    Query(q): Query<PageParams>,
) -> Result<Json<KvPage>> {
    Ok(Json(
        kv::list(&s, &slug, q.prefix.as_deref(), q.after.as_deref(), q.limit).await?,
    ))
}

/// The raw value with its content type; `X-Floor-Expires-At` when it expires. A missing key is
/// a 404 with the code `no_such_key`, so clients can tell it from an unknown project.
async fn kv_get(
    State(s): State<DataState>,
    Path((slug, key)): Path<(String, String)>,
) -> Result<Response> {
    let Some(e) = kv::lookup(&s, &slug, &key).await? else {
        let body = floor::api::ErrorBody {
            error: floor::api::ErrorDetail {
                code: "no_such_key".to_owned(),
                message: format!("no key {key:?}"),
            },
        };
        return Ok((StatusCode::NOT_FOUND, Json(body)).into_response());
    };
    let mut res = e.value.into_response();
    let headers = res.headers_mut();
    if let Ok(ct) = HeaderValue::from_str(&e.content_type) {
        headers.insert(CONTENT_TYPE, ct);
    }
    if let Some(at) = e.expires_at.and_then(|t| t.format(&Rfc3339).ok())
        && let Ok(v) = HeaderValue::from_str(&at)
    {
        headers.insert("x-floor-expires-at", v);
    }
    Ok(res)
}

#[derive(Debug, Deserialize)]
struct PutParams {
    /// Seconds until the key expires.
    ttl: Option<i64>,
}

/// The request body is the value; its `Content-Type` is stored with it.
async fn kv_put(
    State(s): State<DataState>,
    Path((slug, key)): Path<(String, String)>,
    Query(q): Query<PutParams>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<KvKey>> {
    let ct = headers.get(CONTENT_TYPE).and_then(|v| v.to_str().ok());
    Ok(Json(kv::put(&s, &slug, &key, &body, ct, q.ttl).await?))
}

async fn kv_delete(
    State(s): State<DataState>,
    Path((slug, key)): Path<(String, String)>,
) -> Result<StatusCode> {
    kv::delete(&s, &slug, &key).await?;
    Ok(StatusCode::NO_CONTENT)
}

// --- blobs -----------------------------------------------------------------------------------

async fn blob_store(State(s): State<DataState>) -> Result<Json<BlobStore>> {
    Ok(Json(blob::store_info(&s).await?))
}

/// Count usage now instead of waiting for the next 15-minute pass.
async fn blob_scan(State(s): State<DataState>) -> Result<Json<BlobStore>> {
    blob::scan(&s).await?;
    Ok(Json(blob::store_info(&s).await?))
}

async fn get_blob_rules(
    State(s): State<DataState>,
    Path(slug): Path<String>,
) -> Result<Json<Vec<BlobRule>>> {
    Ok(Json(blob::rules(&s, &slug).await?))
}

async fn set_blob_rules(
    State(s): State<DataState>,
    Extension(p): Extension<Principal>,
    Path(slug): Path<String>,
    Json(body): Json<Vec<BlobRule>>,
) -> Result<Json<Vec<BlobRule>>> {
    Ok(Json(blob::set_rules(&s, &slug, body, &p.actor()).await?))
}

#[derive(Debug, Deserialize)]
struct BlobPageParams {
    prefix: Option<String>,
    after: Option<String>,
    limit: Option<usize>,
}

async fn blob_list(
    State(s): State<DataState>,
    Path(slug): Path<String>,
    Query(q): Query<BlobPageParams>,
) -> Result<Json<BlobPage>> {
    Ok(Json(
        blob::list(&s, &slug, q.prefix.as_deref(), q.after.as_deref(), q.limit).await?,
    ))
}

/// Prefixes in a project's blob space that hold Floor's own files: deployed sites and worker
/// components (what production serves and runs) and camera recordings. A project's token can't
/// write or delete them there.
fn check_reserved(key: &str) -> Result<()> {
    let key = key.trim_start_matches('/');
    if key.starts_with("deploys/") || key.starts_with("media/recordings/") {
        return Err(Error::forbidden(format!(
            "{key}: Floor keeps deployments and recordings here; they change only through deploys and media"
        )));
    }
    Ok(())
}

async fn blob_upload_url(
    State(s): State<DataState>,
    Path(slug): Path<String>,
    Json(body): Json<UploadUrlRequest>,
) -> Result<Json<SignedUrl>> {
    check_reserved(&body.key)?;
    Ok(Json(blob::upload_url(&s, &slug, body).await?))
}

async fn blob_download_url(
    State(s): State<DataState>,
    Path(slug): Path<String>,
    Json(body): Json<DownloadUrlRequest>,
) -> Result<Json<SignedUrl>> {
    Ok(Json(blob::download_url(&s, &slug, body).await?))
}

async fn blob_delete(
    State(s): State<DataState>,
    Extension(p): Extension<Principal>,
    Path((slug, key)): Path<(String, String)>,
) -> Result<StatusCode> {
    check_reserved(&key)?;
    blob::delete(&s, &slug, &key, &p.actor()).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn multipart_create(
    State(s): State<DataState>,
    Path(slug): Path<String>,
    Json(body): Json<CreateMultipart>,
) -> Result<(StatusCode, Json<Multipart>)> {
    check_reserved(&body.key)?;
    Ok((
        StatusCode::CREATED,
        Json(blob::create_multipart(&s, &slug, body).await?),
    ))
}

async fn multipart_sign(
    State(s): State<DataState>,
    Path(slug): Path<String>,
    Json(body): Json<SignParts>,
) -> Result<Json<SignedParts>> {
    Ok(Json(blob::sign_parts(&s, &slug, body).await?))
}

async fn multipart_parts(
    State(s): State<DataState>,
    Path(slug): Path<String>,
    Json(body): Json<MultipartRef>,
) -> Result<Json<Vec<UploadedPart>>> {
    Ok(Json(blob::list_parts(&s, &slug, body).await?))
}

async fn multipart_complete(
    State(s): State<DataState>,
    Path(slug): Path<String>,
    Json(body): Json<CompleteMultipart>,
) -> Result<Json<BlobObject>> {
    Ok(Json(blob::complete_multipart(&s, &slug, body).await?))
}

async fn multipart_abort(
    State(s): State<DataState>,
    Path(slug): Path<String>,
    Json(body): Json<MultipartRef>,
) -> Result<StatusCode> {
    blob::abort_multipart(&s, &slug, body).await?;
    Ok(StatusCode::NO_CONTENT)
}

// --- backups ---------------------------------------------------------------------------------

async fn backup_status(State(s): State<DataState>) -> Result<Json<BackupStatus>> {
    Ok(Json(backups::status(&s).await?))
}

/// Starts a backup in the background (202); follow it in the status.
async fn start_backup(
    State(s): State<DataState>,
    Extension(p): Extension<Principal>,
    Json(body): Json<StartBackup>,
) -> Result<(StatusCode, Json<BackupRun>)> {
    let kind = match body.kind.as_deref() {
        Some(k) => backups::Kind::parse(k)?,
        None => {
            let none_yet = backups::status(&s).await?.backups.is_empty();
            if none_yet {
                backups::Kind::Full
            } else {
                backups::Kind::Diff
            }
        }
    };
    Ok((
        StatusCode::ACCEPTED,
        Json(backups::start(&s, kind, &p.actor())?),
    ))
}

async fn report_drill(
    State(s): State<DataState>,
    Extension(p): Extension<Principal>,
    Json(body): Json<ReportDrill>,
) -> Result<(StatusCode, Json<RestoreDrill>)> {
    Ok((
        StatusCode::CREATED,
        Json(backups::record_drill(&s, body, &p.actor()).await?),
    ))
}

// --- ingest ----------------------------------------------------------------------------------

async fn all_ingest(State(s): State<DataState>) -> Result<Json<Vec<IngestRule>>> {
    Ok(Json(ingest::list(&s, None).await?))
}

async fn project_ingest(
    State(s): State<DataState>,
    Path(slug): Path<String>,
) -> Result<Json<Vec<IngestRule>>> {
    Ok(Json(ingest::list(&s, Some(&slug)).await?))
}

async fn get_ingest(
    State(s): State<DataState>,
    Path((slug, name)): Path<(String, String)>,
) -> Result<Json<IngestRule>> {
    Ok(Json(ingest::get(&s, &slug, &name).await?))
}

/// Creates the table (or adds missing columns) and saves the rule.
async fn put_ingest(
    State(s): State<DataState>,
    Extension(p): Extension<Principal>,
    Path((slug, name)): Path<(String, String)>,
    Json(body): Json<PutIngestRule>,
) -> Result<Json<IngestRule>> {
    Ok(Json(ingest::put(&s, &slug, &name, body, &p.actor()).await?))
}

/// Stops ingesting; the table and its rows stay.
async fn delete_ingest(
    State(s): State<DataState>,
    Path((slug, name)): Path<(String, String)>,
) -> Result<StatusCode> {
    ingest::delete(&s, &slug, &name).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The row a payload would become, without writing it.
async fn test_ingest(
    State(s): State<DataState>,
    Path((slug, name)): Path<(String, String)>,
    Json(body): Json<TestIngest>,
) -> Result<Json<serde_json::Value>> {
    Ok(Json(ingest::test(&s, &slug, &name, body).await?))
}

// --- SQL editor -----------------------------------------------------------------------------

/// The audit log's line for a run: what kind, and the start of the statement.
fn sql_note(slug: &str, action: &str, sql: &str) -> floor_core::AuditNote {
    let mut short: String = sql.split_whitespace().collect::<Vec<_>>().join(" ");
    if short.chars().count() > 200 {
        short = short.chars().take(200).collect::<String>() + "…";
    }
    floor_core::AuditNote {
        action: Some(action.into()),
        project: Some(slug.into()),
        target: Some(short),
        ..Default::default()
    }
}

async fn sql_run(
    State(s): State<DataState>,
    Extension(p): Extension<Principal>,
    Path(slug): Path<String>,
    Json(body): Json<floor::api::SqlRun>,
) -> Result<(
    Extension<floor_core::AuditNote>,
    Json<floor::api::SqlResult>,
)> {
    let action = if body.write { "sql.write" } else { "sql.read" };
    let r = crate::editor::run(&s, &slug, &p.actor(), &body.sql, body.write).await?;
    Ok((Extension(sql_note(&slug, action, &body.sql)), Json(r)))
}

#[derive(Debug, Deserialize)]
struct SqlText {
    sql: String,
}

async fn sql_explain(
    State(s): State<DataState>,
    Extension(p): Extension<Principal>,
    Path(slug): Path<String>,
    Json(body): Json<SqlText>,
) -> Result<(
    Extension<floor_core::AuditNote>,
    Json<floor::api::SqlResult>,
)> {
    let r = crate::editor::explain(&s, &slug, &p.actor(), &body.sql).await?;
    Ok((
        Extension(sql_note(&slug, "sql.explain", &body.sql)),
        Json(r),
    ))
}

async fn sql_commit(
    State(s): State<DataState>,
    Extension(p): Extension<Principal>,
    Path((slug, id)): Path<(String, uuid::Uuid)>,
) -> Result<Json<floor::api::SqlFinished>> {
    Ok(Json(
        crate::editor::finish(&s, &slug, &p.actor(), id, true).await?,
    ))
}

async fn sql_rollback(
    State(s): State<DataState>,
    Extension(p): Extension<Principal>,
    Path((slug, id)): Path<(String, uuid::Uuid)>,
) -> Result<Json<floor::api::SqlFinished>> {
    Ok(Json(
        crate::editor::finish(&s, &slug, &p.actor(), id, false).await?,
    ))
}

async fn sql_schema(
    State(s): State<DataState>,
    Path(slug): Path<String>,
) -> Result<Json<Vec<floor::api::SqlTable>>> {
    Ok(Json(crate::editor::schema(&s, &slug).await?))
}

#[derive(Debug, Deserialize)]
struct HistoryQuery {
    limit: Option<i64>,
}

async fn sql_history(
    State(s): State<DataState>,
    Path(slug): Path<String>,
    Query(q): Query<HistoryQuery>,
) -> Result<Json<Vec<floor::api::SqlRunRecord>>> {
    Ok(Json(
        crate::editor::history(&s, &slug, q.limit.unwrap_or(50)).await?,
    ))
}

async fn list_saved(
    State(s): State<DataState>,
    Path(slug): Path<String>,
) -> Result<Json<Vec<floor::api::SavedQuery>>> {
    Ok(Json(crate::editor::list_saved(&s, &slug).await?))
}

async fn create_saved(
    State(s): State<DataState>,
    Extension(p): Extension<Principal>,
    Path(slug): Path<String>,
    Json(body): Json<floor::api::PutSavedQuery>,
) -> Result<(StatusCode, Json<floor::api::SavedQuery>)> {
    Ok((
        StatusCode::CREATED,
        Json(crate::editor::create_saved(&s, &slug, &p.actor(), body).await?),
    ))
}

async fn update_saved(
    State(s): State<DataState>,
    Extension(p): Extension<Principal>,
    Path((slug, id)): Path<(String, uuid::Uuid)>,
    Json(body): Json<floor::api::PutSavedQuery>,
) -> Result<Json<floor::api::SavedQuery>> {
    Ok(Json(
        crate::editor::update_saved(&s, &slug, &p.actor(), id, body).await?,
    ))
}

async fn delete_saved(
    State(s): State<DataState>,
    Path((slug, id)): Path<(String, uuid::Uuid)>,
) -> Result<StatusCode> {
    crate::editor::delete_saved(&s, &slug, id).await?;
    Ok(StatusCode::NO_CONTENT)
}
