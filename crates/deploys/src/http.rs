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
use floor::api::{
    BuildVariable, CreateDeployment, DeployToken, DeployVariable, Deployment, DeploymentDetail,
    GithubRepositories, GithubTokenExchange, LinkRepo, LinkedRepo, PutDeployVariable, ReleaseFile,
};
use floor_core::{Error, Result};
use floor_engine::functions::calls;
use floor_identity::Principal;
use serde::Deserialize;
use uuid::Uuid;

use crate::{DeploysState, bundles, deployments, functions, oidc, quotas, repos, sites, variables};

pub fn deployer_router(state: DeploysState) -> Router {
    Router::new()
        .route("/projects/{slug}/deployments", get(list).post(create))
        .route("/projects/{slug}/deployments/{id}", get(detail))
        .route(
            "/projects/{slug}/deployments/{id}/site",
            put(site).layer(DefaultBodyLimit::max(sites::MAX_UPLOAD)),
        )
        .route("/projects/{slug}/build-env", get(build_env))
        .route(
            "/projects/{slug}/bundles",
            // The upload streams to disk under its own 2 GB limit.
            get(bundles_list)
                .post(bundle_upload)
                .layer(DefaultBodyLimit::disable()),
        )
        .route("/projects/{slug}/bundles/{release}", get(bundle_download))
        .route("/projects/{slug}/deployments/{id}/promote", post(promote))
        .route("/projects/{slug}/deployments/{id}/activate", post(activate))
        .route(
            "/projects/{slug}/previews/{pr}",
            axum::routing::delete(remove_previews),
        )
        .with_state(state)
}

/// Every project's deployments and repositories, and teams' app limits: super users only
/// (`/v1/admin`).
pub fn admin_router(state: DeploysState) -> Router {
    Router::new()
        .route("/deployments", get(all))
        .route("/repos", get(all_repos))
        .route("/orgs/{slug}/app-limits", get(limits_get).put(limits_put))
        .with_state(state)
}

pub fn operator_router(state: DeploysState) -> Router {
    Router::new()
        .route("/github/repositories", get(github_repositories))
        .route(
            "/github/repositories/{owner}/{name}/branches",
            get(github_branches),
        )
        .route(
            "/github/repositories/{owner}/{name}/floor-toml",
            get(github_floor_toml),
        )
        .route(
            "/projects/{slug}/targets/{name}",
            axum::routing::delete(remove_target),
        )
        .route("/projects/{slug}/repos", get(project_repos).post(link))
        .route(
            "/projects/{slug}/repos/{owner}/{name}",
            axum::routing::delete(unlink),
        )
        .route("/projects/{slug}/functions", get(functions_status))
        .route("/projects/{slug}/functions/calls", get(functions_calls))
        .route("/projects/{slug}/functions/calls/{id}", get(functions_call))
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

/// A `.floor` release file: every target in it deploys.
async fn bundle_upload(
    State(s): State<DeploysState>,
    Path(slug): Path<String>,
    Extension(who): Extension<Principal>,
    body: axum::body::Body,
) -> Result<(StatusCode, Json<Vec<Deployment>>)> {
    Ok((
        StatusCode::ACCEPTED,
        Json(bundles::upload(&s, &slug, &who, body).await?),
    ))
}

async fn bundles_list(
    State(s): State<DeploysState>,
    Path(slug): Path<String>,
) -> Result<Json<Vec<ReleaseFile>>> {
    Ok(Json(bundles::list(&s, &slug).await?))
}

/// A kept `.floor` file, to keep or ship again.
async fn bundle_download(
    State(s): State<DeploysState>,
    Path((slug, release)): Path<(String, String)>,
) -> Result<axum::response::Response> {
    let path = bundles::path(&s, &slug, &release).await?;
    let file = tokio::fs::File::open(&path)
        .await
        .map_err(|e| Error::Internal(e.into()))?;
    let stream = futures_util::stream::unfold(file, |mut f| async move {
        use tokio::io::AsyncReadExt as _;
        let mut buf = vec![0u8; 256 * 1024];
        match f.read(&mut buf).await {
            Ok(0) => None,
            Ok(n) => {
                buf.truncate(n);
                Some((Ok::<_, std::io::Error>(Bytes::from(buf)), f))
            }
            Err(e) => Some((Err(e), f)),
        }
    });
    axum::response::Response::builder()
        .header("content-type", "application/x-tar")
        .header(
            "content-disposition",
            format!("attachment; filename=\"{release}.floor\""),
        )
        .body(axum::body::Body::from_stream(stream))
        .map_err(|e| Error::Internal(e.into()))
}

/// The variables a CI build of the project gets, secrets included: a linked repo's run or an
/// operator, never a product's own service token.
async fn build_env(
    State(s): State<DeploysState>,
    Path(slug): Path<String>,
    Extension(who): Extension<Principal>,
) -> Result<Json<Vec<BuildVariable>>> {
    if !matches!(
        who,
        Principal::Deploy { .. }
            | Principal::Operator { .. }
            | Principal::Member { .. }
            | Principal::AdminToken
    ) {
        return Err(Error::forbidden(
            "build variables are for a linked repo's deploy run, or an operator",
        ));
    }
    Ok(Json(variables::build_env(&s, &slug).await?))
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

async fn github_branches(
    State(s): State<DeploysState>,
    Path((owner, name)): Path<(String, String)>,
) -> Result<Json<floor::api::GithubBranches>> {
    Ok(Json(
        crate::github::branches(&s, &format!("{owner}/{name}")).await?,
    ))
}

#[derive(Deserialize)]
struct OnBranch {
    branch: String,
}

async fn github_floor_toml(
    State(s): State<DeploysState>,
    Path((owner, name)): Path<(String, String)>,
    Query(q): Query<OnBranch>,
) -> Result<Json<floor::api::GithubFloorToml>> {
    Ok(Json(
        crate::github::floor_toml(&s, &format!("{owner}/{name}"), &q.branch).await?,
    ))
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
    Extension(who): Extension<Principal>,
    Json(body): Json<LinkRepo>,
) -> Result<(StatusCode, Json<LinkedRepo>)> {
    // Floor's GitHub App reads every repository it was given, not only this team's: a customer
    // may link only one their team has already (another environment's branch). Super admins link the
    // first one until teams install the App themselves. Floor's own team links any for its projects.
    if matches!(who, Principal::Member { .. })
        && !repos::team_has(&s, &slug, &body.repository).await?
        && !repos::is_floors(&s, &slug).await?
    {
        return Err(Error::forbidden(
            "linking a new repository is for Floor's super admins for now; ask them to link yours",
        ));
    }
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

#[derive(Deserialize)]
struct FunctionsParams {
    lines: Option<bool>,
}

async fn functions_status(
    State(s): State<DeploysState>,
    Path(slug): Path<String>,
    Query(p): Query<FunctionsParams>,
) -> Result<Json<functions::Status>> {
    let lines = p.lines.unwrap_or(true);
    Ok(Json(functions::status(&s, &slug, lines).await?))
}

#[derive(Deserialize)]
struct CallsParams {
    limit: Option<usize>,
    before: Option<Uuid>,
    kind: Option<String>,
    result: Option<String>,
    cold: Option<bool>,
    q: Option<String>,
}

async fn functions_calls(
    State(s): State<DeploysState>,
    Path(slug): Path<String>,
    Query(p): Query<CallsParams>,
) -> Result<Json<calls::Page>> {
    let some = |v: Option<String>| v.filter(|v| !v.is_empty());
    let filter = calls::Filter {
        limit: p.limit.unwrap_or(50),
        before: p.before,
        kind: some(p.kind),
        result: some(p.result),
        cold: p.cold.unwrap_or(false),
        q: some(p.q),
    };
    Ok(Json(functions::calls(&s, &slug, &filter).await?))
}

async fn functions_call(
    State(s): State<DeploysState>,
    Path((slug, id)): Path<(String, Uuid)>,
) -> Result<Json<functions::CallStatus>> {
    Ok(Json(functions::call(&s, &slug, id).await?))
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

async fn limits_get(
    State(s): State<DeploysState>,
    Path(slug): Path<String>,
) -> Result<Json<quotas::TeamAppLimits>> {
    Ok(Json(
        quotas::get(&s.db, &s.config.team_limits, &slug).await?,
    ))
}

async fn limits_put(
    State(s): State<DeploysState>,
    Path(slug): Path<String>,
    Json(body): Json<quotas::PutTeamLimits>,
) -> Result<Json<quotas::TeamAppLimits>> {
    Ok(Json(
        quotas::put(&s.db, &s.config.team_limits, &slug, body).await?,
    ))
}
