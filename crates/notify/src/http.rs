//! Notify routes, mounted by floord under `/v1`.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, post};
use axum::{Extension, Json, Router};
use floor::api::{
    AddSuppression, CreateEmailDomain, CreateEmailSender, EmailDomain, EmailOverview,
    EmailSender, Message, MessageDetail, MessageProvider, MessageStats, MessagingOverview,
    PushToken, PutProvider, PutTemplate, RegisterPushToken, SendMessage, Suppression, Template,
    TestProvider, TestTemplate,
};
use floor_core::Result;
use floor_identity::Principal;
use serde::Deserialize;
use uuid::Uuid;

use crate::{NotifyState, email, messages, providers, push, templates};

/// Operator routes; floord wraps them in `require_operator`.
pub fn operator_router(state: NotifyState) -> Router {
    Router::new()
        .route("/messages", get(all_messages))
        .route("/messages/stats", get(all_stats))
        .route("/messages/{id}", get(any_message))
        .route("/messages/{id}/retry", post(any_retry))
        .route("/templates", get(all_templates))
        .route("/email", get(overview))
        .route("/email/domains", post(add_domain))
        .route("/email/domains/{id}", get(get_domain).delete(remove_domain))
        .route("/email/domains/{id}/check", post(check_domain))
        .route("/email/senders", post(add_sender))
        .route("/email/senders/{id}", delete(remove_sender))
        .route(
            "/email/suppressions",
            get(list_suppressions).post(add_suppression),
        )
        .route("/email/suppressions/{address}", delete(remove_suppression))
        .with_state(state)
}

/// Routes a project's own backend may call too; floord wraps them in `require_project_caller`.
pub fn project_router(state: NotifyState) -> Router {
    Router::new()
        .route("/projects/{slug}/messages", get(list).post(send))
        .route("/projects/{slug}/messages/stats", get(project_stats))
        .route("/projects/{slug}/messages/{id}", get(detail))
        .route("/projects/{slug}/messages/{id}/retry", post(retry))
        .route("/projects/{slug}/templates", get(project_templates))
        .route(
            "/projects/{slug}/templates/{name}",
            get(get_template).put(put_template).delete(delete_template),
        )
        .route(
            "/projects/{slug}/templates/{name}/test",
            post(test_template),
        )
        .route("/projects/{slug}/messaging", get(messaging))
        .route("/projects/{slug}/messaging/providers", post(add_provider))
        .route(
            "/projects/{slug}/messaging/providers/{id}",
            axum::routing::patch(change_provider).delete(remove_provider),
        )
        .route(
            "/projects/{slug}/messaging/providers/{id}/test",
            post(test_provider),
        )
        .route(
            "/projects/{slug}/push/tokens",
            get(push_tokens).put(register_push_token),
        )
        .route(
            "/projects/{slug}/push/tokens/{token}",
            delete(unregister_push_token),
        )
        .with_state(state)
}

#[derive(Debug, Deserialize)]
struct LogParams {
    project: Option<String>,
    status: Option<String>,
    limit: Option<i64>,
}

async fn all_messages(
    State(s): State<NotifyState>,
    Query(q): Query<LogParams>,
) -> Result<Json<Vec<Message>>> {
    Ok(Json(
        messages::list(&s, q.project.as_deref(), q.status.as_deref(), q.limit).await?,
    ))
}

async fn all_stats(
    State(s): State<NotifyState>,
    Query(q): Query<LogParams>,
) -> Result<Json<MessageStats>> {
    Ok(Json(messages::stats(&s, q.project.as_deref()).await?))
}

async fn any_message(
    State(s): State<NotifyState>,
    Path(id): Path<Uuid>,
) -> Result<Json<MessageDetail>> {
    Ok(Json(messages::detail(&s, None, id).await?))
}

async fn any_retry(
    State(s): State<NotifyState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<Uuid>,
) -> Result<Json<Message>> {
    Ok(Json(messages::retry(&s, None, id, &p.actor()).await?))
}

async fn all_templates(State(s): State<NotifyState>) -> Result<Json<Vec<Template>>> {
    Ok(Json(templates::list(&s, None).await?))
}

async fn overview(State(s): State<NotifyState>) -> Result<Json<EmailOverview>> {
    Ok(Json(email::overview(&s).await?))
}

async fn add_domain(
    State(s): State<NotifyState>,
    Extension(p): Extension<Principal>,
    Json(body): Json<CreateEmailDomain>,
) -> Result<(StatusCode, Json<EmailDomain>)> {
    Ok((
        StatusCode::CREATED,
        Json(email::add_domain(&s, body, &p.actor()).await?),
    ))
}

async fn get_domain(
    State(s): State<NotifyState>,
    Path(id): Path<Uuid>,
) -> Result<Json<EmailDomain>> {
    Ok(Json(email::domain(&s, id).await?))
}

async fn remove_domain(
    State(s): State<NotifyState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode> {
    email::remove_domain(&s, id).await?;
    tracing::info!(domain = %id, actor = %p.actor(), "email domain removed");
    Ok(StatusCode::NO_CONTENT)
}

async fn check_domain(
    State(s): State<NotifyState>,
    Path(id): Path<Uuid>,
) -> Result<Json<EmailDomain>> {
    Ok(Json(email::check(&s, id).await?))
}

async fn add_sender(
    State(s): State<NotifyState>,
    Extension(p): Extension<Principal>,
    Json(body): Json<CreateEmailSender>,
) -> Result<(StatusCode, Json<EmailSender>)> {
    Ok((
        StatusCode::CREATED,
        Json(email::add_sender(&s, body, &p.actor()).await?),
    ))
}

async fn remove_sender(State(s): State<NotifyState>, Path(id): Path<Uuid>) -> Result<StatusCode> {
    email::remove_sender(&s, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn list_suppressions(State(s): State<NotifyState>) -> Result<Json<Vec<Suppression>>> {
    Ok(Json(email::suppressions(&s).await?))
}

async fn add_suppression(
    State(s): State<NotifyState>,
    Extension(p): Extension<Principal>,
    Json(body): Json<AddSuppression>,
) -> Result<StatusCode> {
    email::add_suppression(&s, body, &p.actor()).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn remove_suppression(
    State(s): State<NotifyState>,
    Path(address): Path<String>,
) -> Result<StatusCode> {
    email::remove_suppression(&s, &address).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn list(
    State(s): State<NotifyState>,
    Path(slug): Path<String>,
    Query(q): Query<LogParams>,
) -> Result<Json<Vec<Message>>> {
    floor_core::projects::id_for_slug(&s.db, &slug).await?;
    Ok(Json(
        messages::list(&s, Some(&slug), q.status.as_deref(), q.limit).await?,
    ))
}

async fn send(
    State(s): State<NotifyState>,
    Extension(p): Extension<Principal>,
    Path(slug): Path<String>,
    Json(body): Json<SendMessage>,
) -> Result<(StatusCode, Json<Message>)> {
    let (m, created) = messages::send(&s, &slug, body, &p.actor()).await?;
    Ok((
        if created {
            StatusCode::ACCEPTED
        } else {
            StatusCode::OK
        },
        Json(m),
    ))
}

async fn project_stats(
    State(s): State<NotifyState>,
    Path(slug): Path<String>,
) -> Result<Json<MessageStats>> {
    floor_core::projects::id_for_slug(&s.db, &slug).await?;
    Ok(Json(messages::stats(&s, Some(&slug)).await?))
}

async fn detail(
    State(s): State<NotifyState>,
    Path((slug, id)): Path<(String, Uuid)>,
) -> Result<Json<MessageDetail>> {
    Ok(Json(messages::detail(&s, Some(&slug), id).await?))
}

async fn retry(
    State(s): State<NotifyState>,
    Extension(p): Extension<Principal>,
    Path((slug, id)): Path<(String, Uuid)>,
) -> Result<Json<Message>> {
    Ok(Json(
        messages::retry(&s, Some(&slug), id, &p.actor()).await?,
    ))
}

async fn project_templates(
    State(s): State<NotifyState>,
    Path(slug): Path<String>,
) -> Result<Json<Vec<Template>>> {
    Ok(Json(templates::list(&s, Some(&slug)).await?))
}

async fn get_template(
    State(s): State<NotifyState>,
    Path((slug, name)): Path<(String, String)>,
) -> Result<Json<Template>> {
    Ok(Json(templates::get(&s, &slug, &name).await?))
}

async fn put_template(
    State(s): State<NotifyState>,
    Extension(p): Extension<Principal>,
    Path((slug, name)): Path<(String, String)>,
    Json(body): Json<PutTemplate>,
) -> Result<Json<Template>> {
    Ok(Json(
        templates::put(&s, &slug, &name, body, &p.actor()).await?,
    ))
}

async fn delete_template(
    State(s): State<NotifyState>,
    Path((slug, name)): Path<(String, String)>,
) -> Result<StatusCode> {
    templates::delete(&s, &slug, &name).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn test_template(
    State(s): State<NotifyState>,
    Extension(p): Extension<Principal>,
    Path((slug, name)): Path<(String, String)>,
    Json(body): Json<TestTemplate>,
) -> Result<(StatusCode, Json<Message>)> {
    Ok((
        StatusCode::ACCEPTED,
        Json(messages::test_template(&s, &slug, &name, &body.to, body.lang, &p.actor()).await?),
    ))
}

async fn messaging(
    State(s): State<NotifyState>,
    Path(slug): Path<String>,
) -> Result<Json<MessagingOverview>> {
    Ok(Json(providers::overview(&s, &slug).await?))
}

async fn add_provider(
    State(s): State<NotifyState>,
    Extension(p): Extension<Principal>,
    Path(slug): Path<String>,
    Json(body): Json<PutProvider>,
) -> Result<(StatusCode, Json<MessageProvider>)> {
    Ok((
        StatusCode::CREATED,
        Json(providers::create(&s, &slug, body, &p.actor()).await?),
    ))
}

async fn change_provider(
    State(s): State<NotifyState>,
    Path((slug, id)): Path<(String, Uuid)>,
    Json(body): Json<PutProvider>,
) -> Result<Json<MessageProvider>> {
    Ok(Json(providers::update(&s, &slug, id, body).await?))
}

async fn remove_provider(
    State(s): State<NotifyState>,
    Path((slug, id)): Path<(String, Uuid)>,
) -> Result<StatusCode> {
    providers::delete(&s, &slug, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn test_provider(
    State(s): State<NotifyState>,
    Extension(p): Extension<Principal>,
    Path((slug, id)): Path<(String, Uuid)>,
    Json(body): Json<TestProvider>,
) -> Result<Json<Message>> {
    Ok(Json(
        providers::test(&s, &slug, id, &body.to, &p.actor()).await?,
    ))
}

#[derive(Debug, Deserialize)]
struct TokenParams {
    user: Option<String>,
}

async fn push_tokens(
    State(s): State<NotifyState>,
    Path(slug): Path<String>,
    Query(q): Query<TokenParams>,
) -> Result<Json<Vec<PushToken>>> {
    Ok(Json(push::tokens(&s, &slug, q.user.as_deref()).await?))
}

async fn register_push_token(
    State(s): State<NotifyState>,
    Path(slug): Path<String>,
    Json(body): Json<RegisterPushToken>,
) -> Result<Json<PushToken>> {
    Ok(Json(push::register(&s, &slug, body).await?))
}

async fn unregister_push_token(
    State(s): State<NotifyState>,
    Path((slug, token)): Path<(String, String)>,
) -> Result<StatusCode> {
    push::unregister(&s, &slug, &token).await?;
    Ok(StatusCode::NO_CONTENT)
}
