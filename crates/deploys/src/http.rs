//! Deploy routes, mounted by floord under `/v1`:
//! - CI's routes (`/projects/{slug}/deployments…`, previews): operators, the project's service
//!   tokens, and deploy tokens from a linked repo's GitHub Actions run;
//! - operators' routes: linked repos, the GitHub App's repositories, variables, every deployment;
//! - the public token exchange (GitHub's OIDC token is the credential).

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Extension, Json, Router};
use floor_api::{
    CreateDeployment, DeployImage, DeployToken, DeployVariable, Deployment, DeploymentDetail,
    GithubRepositories, GithubTokenExchange, LinkRepo, LinkedRepo, PutDeployVariable,
};
use floor_core::{Error, Result};
use floor_identity::Principal;
use serde::Deserialize;
use uuid::Uuid;

use crate::{DeploysState, deployments, oidc, repos, sites, variables};

/// Largest worker component (the runtime's own limit).
const MAX_WASM: usize = 64 * 1024 * 1024;

pub fn deployer_router(state: DeploysState) -> Router {
    Router::new()
        .route("/projects/{slug}/deployments", get(list).post(create))
        .route("/projects/{slug}/deployments/{id}", get(detail))
        .route(
            "/projects/{slug}/deployments/{id}/site",
            put(site).layer(DefaultBodyLimit::max(sites::MAX_UPLOAD)),
        )
        .route(
            "/projects/{slug}/deployments/{id}/worker",
            put(worker).layer(DefaultBodyLimit::max(MAX_WASM)),
        )
        .route("/projects/{slug}/deployments/{id}/image", post(image))
        .route("/projects/{slug}/deployments/{id}/promote", post(promote))
        .route("/projects/{slug}/deployments/{id}/activate", post(activate))
        .route(
            "/projects/{slug}/previews/{pr}",
            axum::routing::delete(remove_previews),
        )
        .with_state(state)
}

pub fn operator_router(state: DeploysState) -> Router {
    Router::new()
        .route("/deployments", get(all))
        .route("/repos", get(all_repos))
        .route("/github/repositories", get(github_repositories))
        .route(
            "/projects/{slug}/targets/{name}",
            axum::routing::delete(remove_target),
        )
        .route("/projects/{slug}/repos", get(project_repos).post(link))
        .route(
            "/projects/{slug}/repos/{owner}/{name}",
            axum::routing::delete(unlink),
        )
        .route("/projects/{slug}/deploy-variables", get(vars))
        .route(
            "/projects/{slug}/deploy-variables/{environment}/{name}",
            put(var_put).delete(var_delete),
        )
        .with_state(state)
}

pub fn public_router(state: DeploysState) -> Router {
    Router::new()
        .route("/deploy-tokens/github", post(exchange))
        .route("/github/webhook", post(github_webhook))
        .with_state(state)
}

#[derive(Deserialize)]
struct ListParams {
    target: Option<String>,
    limit: Option<i64>,
}

async fn list(
    State(s): State<DeploysState>,
    Path(slug): Path<String>,
    Query(p): Query<ListParams>,
) -> Result<Json<Vec<Deployment>>> {
    Ok(Json(
        deployments::list(&s, Some(&slug), p.target.as_deref(), p.limit.unwrap_or(50)).await?,
    ))
}

async fn all(
    State(s): State<DeploysState>,
    Query(p): Query<ListParams>,
) -> Result<Json<Vec<Deployment>>> {
    Ok(Json(
        deployments::list(&s, None, p.target.as_deref(), p.limit.unwrap_or(100)).await?,
    ))
}

async fn create(
    State(s): State<DeploysState>,
    Path(slug): Path<String>,
    Extension(who): Extension<Principal>,
    Json(body): Json<CreateDeployment>,
) -> Result<(StatusCode, Json<Deployment>)> {
    Ok((
        StatusCode::CREATED,
        Json(deployments::create(&s, &slug, body, &who).await?),
    ))
}

async fn detail(
    State(s): State<DeploysState>,
    Path((slug, id)): Path<(String, Uuid)>,
) -> Result<Json<DeploymentDetail>> {
    Ok(Json(deployments::detail(&s, &slug, id).await?))
}

async fn site(
    State(s): State<DeploysState>,
    Path((slug, id)): Path<(String, Uuid)>,
    Extension(who): Extension<Principal>,
    body: Bytes,
) -> Result<Json<Deployment>> {
    deployments::check_filler(&s, &slug, id, &who).await?;
    if body.is_empty() {
        return Err(Error::invalid("send the site as a .tar.gz body"));
    }
    Ok(Json(deployments::upload_site(&s, &slug, id, body).await?))
}

async fn worker(
    State(s): State<DeploysState>,
    Path((slug, id)): Path<(String, Uuid)>,
    Extension(who): Extension<Principal>,
    body: Bytes,
) -> Result<Json<Deployment>> {
    deployments::check_filler(&s, &slug, id, &who).await?;
    Ok(Json(
        deployments::upload_worker(&s, &slug, id, body.to_vec()).await?,
    ))
}

async fn image(
    State(s): State<DeploysState>,
    Path((slug, id)): Path<(String, Uuid)>,
    Extension(who): Extension<Principal>,
    Json(body): Json<DeployImage>,
) -> Result<(StatusCode, Json<Deployment>)> {
    deployments::check_filler(&s, &slug, id, &who).await?;
    Ok((
        StatusCode::ACCEPTED,
        Json(deployments::deploy_image(&s, &slug, id, &body.image).await?),
    ))
}

async fn promote(
    State(s): State<DeploysState>,
    Path((slug, id)): Path<(String, Uuid)>,
    Extension(who): Extension<Principal>,
) -> Result<Json<Deployment>> {
    Ok(Json(deployments::promote(&s, &slug, id, &who).await?))
}

async fn activate(
    State(s): State<DeploysState>,
    Path((slug, id)): Path<(String, Uuid)>,
    Extension(who): Extension<Principal>,
) -> Result<Json<Deployment>> {
    if let Principal::Deploy { environment, .. } = &who
        && environment != "production"
    {
        return Err(Error::forbidden("this run may only deploy previews"));
    }
    Ok(Json(deployments::activate(&s, &slug, id, &who).await?))
}

async fn remove_previews(
    State(s): State<DeploysState>,
    Path((slug, pr)): Path<(String, i32)>,
    Extension(who): Extension<Principal>,
) -> Result<Json<serde_json::Value>> {
    // CI removes only its own repository's previews, and a PR's run only that PR's.
    let repository = match &who {
        Principal::Deploy {
            repository,
            pr: own,
            ..
        } => {
            if own.is_some_and(|own| own != pr) {
                return Err(Error::forbidden(
                    "this run may remove only its own pull request's previews",
                ));
            }
            Some(repository.as_str())
        }
        _ => None,
    };
    let n = deployments::remove_previews(&s, &slug, pr, repository).await?;
    Ok(Json(serde_json::json!({ "removed": n })))
}

async fn remove_target(
    State(s): State<DeploysState>,
    Path((slug, name)): Path<(String, String)>,
) -> Result<Json<serde_json::Value>> {
    let n = deployments::remove_target(&s, &slug, &name).await?;
    Ok(Json(serde_json::json!({ "stopped": n })))
}

async fn all_repos(State(s): State<DeploysState>) -> Result<Json<Vec<LinkedRepo>>> {
    Ok(Json(repos::list(&s, None).await?))
}

/// What the Floor GitHub App can read, for picking a repository to link.
async fn github_repositories(State(s): State<DeploysState>) -> Result<Json<GithubRepositories>> {
    Ok(Json(crate::github::repositories(&s).await?))
}

async fn project_repos(
    State(s): State<DeploysState>,
    Path(slug): Path<String>,
) -> Result<Json<Vec<LinkedRepo>>> {
    Ok(Json(repos::list(&s, Some(&slug)).await?))
}

async fn link(
    State(s): State<DeploysState>,
    Path(slug): Path<String>,
    Json(body): Json<LinkRepo>,
) -> Result<(StatusCode, Json<LinkedRepo>)> {
    Ok((
        StatusCode::CREATED,
        Json(repos::link(&s, &slug, body).await?),
    ))
}

async fn unlink(
    State(s): State<DeploysState>,
    Path((slug, owner, name)): Path<(String, String, String)>,
) -> Result<StatusCode> {
    repos::unlink(&s, &slug, &format!("{owner}/{name}")).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn vars(
    State(s): State<DeploysState>,
    Path(slug): Path<String>,
) -> Result<Json<Vec<DeployVariable>>> {
    Ok(Json(variables::list(&s, &slug).await?))
}

async fn var_put(
    State(s): State<DeploysState>,
    Path((slug, environment, name)): Path<(String, String, String)>,
    Json(body): Json<PutDeployVariable>,
) -> Result<Json<DeployVariable>> {
    Ok(Json(
        variables::put(&s, &slug, &environment, &name, &body.value, body.secret).await?,
    ))
}

async fn var_delete(
    State(s): State<DeploysState>,
    Path((slug, environment, name)): Path<(String, String, String)>,
) -> Result<StatusCode> {
    variables::delete(&s, &slug, &environment, &name).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn exchange(
    State(s): State<DeploysState>,
    Json(body): Json<GithubTokenExchange>,
) -> Result<Json<DeployToken>> {
    Ok(Json(oidc::exchange(&s, body).await?))
}

/// The Floor GitHub App's webhook (signed with its secret).
async fn github_webhook(
    State(s): State<DeploysState>,
    headers: axum::http::HeaderMap,
    body: Bytes,
) -> Result<Json<serde_json::Value>> {
    let header = |n: &str| {
        headers
            .get(n)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_owned()
    };
    Ok(Json(
        crate::github::webhook(
            &s,
            &header("x-github-event"),
            &header("x-hub-signature-256"),
            &body,
        )
        .await?,
    ))
}
