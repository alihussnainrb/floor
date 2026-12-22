//! Admin API routes for projects and secrets, mounted by floord under `/v1`.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, put};
use axum::{Extension, Json, Router};
use floor::api::{CreateEnvironment, CreateProject, Project, PutSecret, SecretInfo, UpdateProject};

use crate::error::{Error, Result};
use crate::{AuditNote, CoreState, TeamScope, projects, secrets};

/// Customers can't point hostnames at their projects yet: nothing proves a name is theirs.
fn customer_hostnames(hostnames: &[String]) -> Result<()> {
    if hostnames.is_empty() {
        Ok(())
    } else {
        Err(Error::forbidden(
            "your own hostnames need Floor's super admins for now; reply to your welcome email",
        ))
    }
}

pub fn router(state: CoreState) -> Router {
    Router::new()
        .route("/projects", get(list_projects).post(create_project))
        .route(
            "/projects/{slug}",
            get(get_project)
                .patch(update_project)
                .delete(delete_project),
        )
        .route(
            "/projects/{slug}/environments",
            axum::routing::post(create_environment),
        )
        .route("/projects/{slug}/secrets", get(list_secrets))
        .route(
            "/projects/{slug}/secrets/{name}",
            put(put_secret).delete(delete_secret),
        )
        .with_state(state)
}

async fn list_projects(
    State(s): State<CoreState>,
    team: Option<Extension<TeamScope>>,
    only: Option<Extension<crate::ProjectFilter>>,
) -> Result<Json<Vec<Project>>> {
    let mut list = match team {
        Some(Extension(TeamScope { org_id: Some(org) })) => {
            projects::list_for_org(&s.db, org).await?
        }
        Some(Extension(TeamScope { org_id: None })) => Vec::new(),
        None => projects::list(&s.db).await?,
    };
    if let Some(Extension(crate::ProjectFilter(slugs))) = only {
        list.retain(|p| slugs.contains(&p.slug));
    }
    Ok(Json(list))
}

async fn create_project(
    State(s): State<CoreState>,
    team: Option<Extension<TeamScope>>,
    Json(body): Json<CreateProject>,
) -> Result<(StatusCode, Extension<AuditNote>, Json<Project>)> {
    let org = match team {
        Some(Extension(TeamScope { org_id: Some(org) })) => {
            customer_hostnames(&body.hostnames)?;
            if let Some(cap) = crate::meter::project_cap(org) {
                let have: i64 = sqlx::query_scalar(
                    "SELECT count(*) FROM core.projects WHERE org_id = $1 AND parent_id IS NULL",
                )
                .bind(org)
                .fetch_one(&s.db)
                .await?;
                if have >= cap {
                    return Err(Error::forbidden(format!(
                        "a Free team has up to {cap} projects; move the team to Paid in Billing for more"
                    )));
                }
            }
            Some(org)
        }
        Some(Extension(TeamScope { org_id: None })) => {
            return Err(Error::invalid(
                "name your team first; then make projects in it",
            ));
        }
        None => None,
    };
    let project = projects::create_for(&s.db, body, org).await?;
    let note = AuditNote::project(&project.slug);
    Ok((StatusCode::CREATED, Extension(note), Json(project)))
}

async fn create_environment(
    State(s): State<CoreState>,
    team: Option<Extension<TeamScope>>,
    Path(slug): Path<String>,
    Json(input): Json<CreateEnvironment>,
) -> Result<(StatusCode, Extension<AuditNote>, Json<Project>)> {
    if team.is_some()
        && let Some(h) = &input.hostnames
    {
        customer_hostnames(h)?;
    }
    let p = projects::create_environment(&s.db, &slug, input).await?;
    let note = AuditNote::target(&p.slug);
    Ok((StatusCode::CREATED, Extension(note), Json(p)))
}

async fn get_project(
    State(s): State<CoreState>,
    Path(slug): Path<String>,
) -> Result<Json<Project>> {
    Ok(Json(projects::get(&s.db, &slug).await?))
}

async fn update_project(
    State(s): State<CoreState>,
    team: Option<Extension<TeamScope>>,
    Path(slug): Path<String>,
    Json(body): Json<UpdateProject>,
) -> Result<Json<Project>> {
    if team.is_some()
        && let Some(h) = &body.hostnames
    {
        customer_hostnames(h)?;
    }
    Ok(Json(projects::update(&s.db, &slug, body).await?))
}

async fn delete_project(
    State(s): State<CoreState>,
    Path(slug): Path<String>,
) -> Result<StatusCode> {
    projects::delete(&s.db, &slug).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn list_secrets(
    State(s): State<CoreState>,
    Path(slug): Path<String>,
) -> Result<Json<Vec<SecretInfo>>> {
    Ok(Json(secrets::list(&s.db, &s.secrets, &slug).await?))
}

async fn put_secret(
    State(s): State<CoreState>,
    Path((slug, name)): Path<(String, String)>,
    Json(body): Json<PutSecret>,
) -> Result<Json<SecretInfo>> {
    Ok(Json(
        secrets::put(&s.db, &s.secrets, &slug, &name, &body.value, body.secret).await?,
    ))
}

async fn delete_secret(
    State(s): State<CoreState>,
    Path((slug, name)): Path<(String, String)>,
) -> Result<StatusCode> {
    secrets::delete(&s.db, &slug, &name).await?;
    Ok(StatusCode::NO_CONTENT)
}
