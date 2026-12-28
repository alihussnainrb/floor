//! Admin API routes for projects and secrets, mounted by floord under `/v1`.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, put};
use axum::{Extension, Json, Router};
use floor::api::{CreateEnvironment, CreateProject, Project, PutSecret, SecretInfo, UpdateProject};

use crate::error::{Error, Result};
use crate::{AuditNote, CoreState, ProjectsDomain, TeamScope, projects, secrets};

/// Customers' own hostnames come through the project's domains, which ask for proof that a name is
/// theirs (the gateway's `own`). Here they may keep or drop what the project has (`theirs`), its
/// address on Floor's domain included.
fn customer_hostnames(hostnames: &[String], theirs: &[String]) -> Result<()> {
    if hostnames
        .iter()
        .all(|h| theirs.iter().any(|t| t.eq_ignore_ascii_case(h.trim())))
    {
        Ok(())
    } else {
        Err(Error::forbidden(
            "add a domain of your own under the project's Settings › General, or with `floor domains add`: Floor checks first that it's yours",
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
    domain: Option<Extension<ProjectsDomain>>,
    Json(mut body): Json<CreateProject>,
) -> Result<(StatusCode, Extension<AuditNote>, Json<Project>)> {
    let org = match team {
        Some(Extension(TeamScope { org_id: Some(org) })) => {
            customer_hostnames(&body.hostnames, &[])?;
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
    if let Some(Extension(d)) = &domain
        && body.hostnames.is_empty()
    {
        crate::validate::slug(&body.slug)?;
        match d.check_slug(&body.slug) {
            Ok(()) => body.hostnames = vec![d.address(&body.slug)],
            // A super admin may take a name kept for Floor, but not its address.
            Err(_) if team.is_none() => {}
            Err(e) => return Err(e),
        }
    }
    let project = projects::create_for(&s.db, body, org).await?;
    let note = AuditNote::project(&project.slug);
    Ok((StatusCode::CREATED, Extension(note), Json(project)))
}

async fn create_environment(
    State(s): State<CoreState>,
    team: Option<Extension<TeamScope>>,
    domain: Option<Extension<ProjectsDomain>>,
    Path(slug): Path<String>,
    Json(input): Json<CreateEnvironment>,
) -> Result<(StatusCode, Extension<AuditNote>, Json<Project>)> {
    if team.is_some()
        && let Some(h) = &input.hostnames
    {
        customer_hostnames(h, &[])?;
    }
    let domain = domain.map(|Extension(d)| d);
    let p = projects::create_environment(&s.db, &slug, input, domain.as_ref()).await?;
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
    domain: Option<Extension<ProjectsDomain>>,
    Path(slug): Path<String>,
    Json(body): Json<UpdateProject>,
) -> Result<Json<Project>> {
    if team.is_some()
        && let Some(h) = &body.hostnames
    {
        let project = projects::get(&s.db, &slug).await?;
        // Proven ones are the owners' to remove, under the project's domains.
        let kept: Option<String> = sqlx::query_scalar(
            "SELECT hostname FROM core.domains
              WHERE project_id = $1 AND proven_at IS NOT NULL AND NOT vouched
                AND hostname <> ALL($2) LIMIT 1",
        )
        .bind(project.id)
        .bind(
            h.iter()
                .map(|h| h.trim().trim_end_matches('.').to_ascii_lowercase())
                .collect::<Vec<_>>(),
        )
        .fetch_optional(&s.db)
        .await?;
        if let Some(own) = kept {
            return Err(Error::forbidden(format!(
                "a team's owner removes {own} under the project's Settings › General, or with `floor domains remove`"
            )));
        }
        let mut theirs = project.hostnames;
        // Its address on Floor's domain is its own to take back.
        if let Some(Extension(d)) = &domain
            && d.check_slug(&slug).is_ok()
        {
            theirs.push(d.address(&slug));
        }
        customer_hostnames(h, &theirs)?;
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
