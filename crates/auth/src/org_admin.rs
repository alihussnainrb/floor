//! The console's side of organizations, for operators, under `/v1/projects/{slug}/auth/…`:
//!
//! ```text
//! GET    orgs                          a page of them (?q= name, slug or domain; ?before=; ?limit=)
//! POST   orgs                          make one (`owner` gets the creator role)
//! GET    org-stats                     counts for the page's header
//! GET    orgs/{org}                    PATCH, DELETE
//! GET    orgs/{org}/members            POST adds a user; PATCH, DELETE members/{user}
//! GET    orgs/{org}/invitations        ?all=true for every status; POST, DELETE invitations/{id}
//! GET    orgs/{org}/domains            POST, PATCH, DELETE domains/{id} (verified by the operator)
//! GET    roles                         roles and permissions; POST a role; PATCH, DELETE roles/{key}
//! GET    role-changes                  what changed in what roles may do; POST {id}/undo
//! GET    role-changes/from-code        what would change if the app's code decided
//! POST   permissions                   a `feature:action` permission; DELETE permissions/{key}
//! GET    users/{id}/memberships        a person's organizations
//! ```
//!
//! These work whether or not organizations are on, so a project can set up roles first.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, patch, post};
use axum::{Extension, Json, Router};
use floor::api::{
    AddAuthMember, AddAuthOrgDomain, AuthMember, AuthMembership, AuthOrg, AuthOrgDomain,
    AuthOrgInvitation, AuthOrgStats, AuthOrgs, AuthPermission, AuthRole, AuthRoleChange,
    AuthRoleDiff, AuthRoles, CreateAuthOrg, CreateAuthPermission, InviteAuthMember,
    InvitedAuthMember, SaveAuthRole, SaveAuthRolePermissions, UpdateAuthMember, UpdateAuthOrg,
    UpdateAuthOrgDomain,
};
use floor_core::{Error, Result};
use floor_identity::Principal;
use serde::Deserialize;
use uuid::Uuid;

use crate::orgs::{self, OrgRow};
use crate::{AuthState, Project, code, users};

pub fn routes() -> Router<AuthState> {
    Router::new()
        .route("/projects/{slug}/auth/orgs", get(list).post(create))
        .route("/projects/{slug}/auth/org-stats", get(stats))
        .route(
            "/projects/{slug}/auth/orgs/{org}",
            get(one).patch(update).delete(remove),
        )
        .route(
            "/projects/{slug}/auth/orgs/{org}/members",
            get(members).post(add_member),
        )
        .route(
            "/projects/{slug}/auth/orgs/{org}/members/{user}",
            patch(update_member).delete(remove_member),
        )
        .route(
            "/projects/{slug}/auth/orgs/{org}/invitations",
            get(invitations).post(invite),
        )
        .route(
            "/projects/{slug}/auth/orgs/{org}/invitations/{id}",
            delete(revoke),
        )
        .route(
            "/projects/{slug}/auth/orgs/{org}/domains",
            get(domains).post(add_domain),
        )
        .route(
            "/projects/{slug}/auth/orgs/{org}/domains/{id}",
            patch(update_domain).delete(delete_domain),
        )
        .route("/projects/{slug}/auth/roles", get(roles).post(create_role))
        .route(
            "/projects/{slug}/auth/roles/{key}",
            patch(update_role).delete(delete_role),
        )
        .route(
            "/projects/{slug}/auth/role-changes",
            get(role_changes).post(save_role_changes),
        )
        .route(
            "/projects/{slug}/auth/role-changes/from-code",
            get(changes_from_code),
        )
        .route(
            "/projects/{slug}/auth/role-changes/{id}/undo",
            post(undo_role_change),
        )
        .route("/projects/{slug}/auth/permissions", post(create_permission))
        .route(
            "/projects/{slug}/auth/permissions/{key}",
            delete(delete_permission),
        )
        .route(
            "/projects/{slug}/auth/users/{id}/memberships",
            get(user_memberships),
        )
}

async fn project_org(s: &AuthState, slug: &str, org: &str) -> Result<(Project, OrgRow)> {
    let p = crate::project(&s.db, slug).await?;
    let o = orgs::org(&s.db, p.id, org).await?;
    Ok((p, o))
}

// --- organizations -------------------------------------------------------------------------------

#[derive(Deserialize)]
struct ListQuery {
    q: Option<String>,
    before: Option<String>,
    limit: Option<i64>,
}

async fn list(
    State(s): State<AuthState>,
    Path(slug): Path<String>,
    Query(q): Query<ListQuery>,
) -> Result<Json<AuthOrgs>> {
    let p = crate::project(&s.db, &slug).await?;
    Ok(Json(
        orgs::list(
            &s.db,
            p.id,
            q.q.as_deref(),
            q.before.as_deref(),
            q.limit.unwrap_or(50),
        )
        .await?,
    ))
}

async fn stats(State(s): State<AuthState>, Path(slug): Path<String>) -> Result<Json<AuthOrgStats>> {
    let p = crate::project(&s.db, &slug).await?;
    Ok(Json(orgs::stats(&s.db, p.id).await?))
}

async fn create(
    State(s): State<AuthState>,
    Path(slug): Path<String>,
    Extension(who): Extension<Principal>,
    Json(r): Json<CreateAuthOrg>,
) -> Result<(StatusCode, Json<AuthOrg>)> {
    let p = crate::project(&s.db, &slug).await?;
    let settings = crate::settings::get(&s.db, p.id).await?;
    if let Some(owner) = r.owner {
        users::by_id(&s.db, p.id, owner).await?;
    }
    let o = orgs::create(&s.db, p.id, &settings.orgs, r, "console").await?;
    crate::event(&s.db, p.id, None, "org_created", &o.slug, None).await;
    tracing::info!(project = %slug, org = %o.slug, actor = %who.actor(), "auth organization made");
    Ok((StatusCode::CREATED, Json(o.org(true))))
}

async fn one(
    State(s): State<AuthState>,
    Path((slug, org)): Path<(String, String)>,
) -> Result<Json<AuthOrg>> {
    let (_, o) = project_org(&s, &slug, &org).await?;
    Ok(Json(o.org(true)))
}

async fn update(
    State(s): State<AuthState>,
    Path((slug, org)): Path<(String, String)>,
    Json(r): Json<UpdateAuthOrg>,
) -> Result<Json<AuthOrg>> {
    let (p, o) = project_org(&s, &slug, &org).await?;
    Ok(Json(orgs::update(&s.db, p.id, o.id, r).await?.org(true)))
}

async fn remove(
    State(s): State<AuthState>,
    Path((slug, org)): Path<(String, String)>,
    Extension(who): Extension<Principal>,
) -> Result<StatusCode> {
    let (p, o) = project_org(&s, &slug, &org).await?;
    orgs::delete(&s.db, p.id, o.id).await?;
    crate::event(&s.db, p.id, None, "org_deleted", &o.slug, None).await;
    tracing::info!(project = %slug, org = %o.slug, actor = %who.actor(), "auth organization deleted");
    Ok(StatusCode::NO_CONTENT)
}

// --- members -------------------------------------------------------------------------------------

async fn members(
    State(s): State<AuthState>,
    Path((slug, org)): Path<(String, String)>,
) -> Result<Json<Vec<AuthMember>>> {
    let (p, o) = project_org(&s, &slug, &org).await?;
    Ok(Json(orgs::members(&s.db, p.id, o.id, true, true).await?))
}

async fn add_member(
    State(s): State<AuthState>,
    Path((slug, org)): Path<(String, String)>,
    Json(r): Json<AddAuthMember>,
) -> Result<(StatusCode, Json<AuthMember>)> {
    let (p, o) = project_org(&s, &slug, &org).await?;
    let settings = crate::settings::get(&s.db, p.id).await?;
    let m = orgs::add_member(
        &s.db,
        p.id,
        &settings.orgs,
        &o,
        r.user_id,
        r.role.as_deref(),
        "added",
    )
    .await?;
    Ok((StatusCode::CREATED, Json(m)))
}

async fn update_member(
    State(s): State<AuthState>,
    Path((slug, org, user)): Path<(String, String, Uuid)>,
    Json(r): Json<UpdateAuthMember>,
) -> Result<Json<AuthMember>> {
    let (p, o) = project_org(&s, &slug, &org).await?;
    // An operator may leave an organization without anyone to manage it; its people can't.
    Ok(Json(
        orgs::update_member(&s.db, p.id, o.id, user, r, false).await?,
    ))
}

async fn remove_member(
    State(s): State<AuthState>,
    Path((slug, org, user)): Path<(String, String, Uuid)>,
) -> Result<StatusCode> {
    let (p, o) = project_org(&s, &slug, &org).await?;
    orgs::remove_member(&s.db, p.id, o.id, user, false).await?;
    crate::event(&s.db, p.id, Some(user), "org_removed", &o.slug, None).await;
    Ok(StatusCode::NO_CONTENT)
}

async fn user_memberships(
    State(s): State<AuthState>,
    Path((slug, id)): Path<(String, Uuid)>,
) -> Result<Json<Vec<AuthMembership>>> {
    let p = crate::project(&s.db, &slug).await?;
    users::by_id(&s.db, p.id, id).await?;
    Ok(Json(orgs::memberships(&s.db, p.id, id, true).await?))
}

// --- invitations ---------------------------------------------------------------------------------

#[derive(Deserialize)]
struct InvitationsQuery {
    #[serde(default)]
    all: bool,
}

async fn invitations(
    State(s): State<AuthState>,
    Path((slug, org)): Path<(String, String)>,
    Query(q): Query<InvitationsQuery>,
) -> Result<Json<Vec<AuthOrgInvitation>>> {
    let (p, o) = project_org(&s, &slug, &org).await?;
    Ok(Json(orgs::invitations(&s.db, p.id, o.id, q.all).await?))
}

async fn invite(
    State(s): State<AuthState>,
    Path((slug, org)): Path<(String, String)>,
    Extension(who): Extension<Principal>,
    Json(r): Json<InviteAuthMember>,
) -> Result<(StatusCode, Json<InvitedAuthMember>)> {
    let (p, o) = project_org(&s, &slug, &org).await?;
    let settings = crate::settings::get(&s.db, p.id).await?;
    let done =
        crate::org_http::send_invitation(&s, &p, &settings, &o, r, &who.actor(), true).await?;
    Ok((StatusCode::CREATED, Json(done)))
}

async fn revoke(
    State(s): State<AuthState>,
    Path((slug, org, id)): Path<(String, String, Uuid)>,
) -> Result<StatusCode> {
    let (p, o) = project_org(&s, &slug, &org).await?;
    orgs::revoke_invitation(&s.db, p.id, o.id, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

// --- domains -------------------------------------------------------------------------------------

async fn domains(
    State(s): State<AuthState>,
    Path((slug, org)): Path<(String, String)>,
) -> Result<Json<Vec<AuthOrgDomain>>> {
    let (_, o) = project_org(&s, &slug, &org).await?;
    Ok(Json(orgs::domains(&s.db, o.id).await?))
}

async fn add_domain(
    State(s): State<AuthState>,
    Path((slug, org)): Path<(String, String)>,
    Extension(who): Extension<Principal>,
    Json(r): Json<AddAuthOrgDomain>,
) -> Result<(StatusCode, Json<AuthOrgDomain>)> {
    let (p, o) = project_org(&s, &slug, &org).await?;
    let by = format!("operator:{}", who.actor());
    let d = orgs::add_domain(
        &s.db,
        p.id,
        o.id,
        &r.domain,
        r.enrollment,
        r.verified.then_some(by.as_str()),
    )
    .await?;
    Ok((StatusCode::CREATED, Json(d)))
}

async fn update_domain(
    State(s): State<AuthState>,
    Path((slug, org, id)): Path<(String, String, Uuid)>,
    Extension(who): Extension<Principal>,
    Json(r): Json<UpdateAuthOrgDomain>,
) -> Result<Json<AuthOrgDomain>> {
    let (_, o) = project_org(&s, &slug, &org).await?;
    if r.verified == Some(false) {
        return Err(Error::invalid(
            "a verified domain stays verified; remove it instead",
        ));
    }
    let by = format!("operator:{}", who.actor());
    Ok(Json(
        orgs::update_domain(
            &s.db,
            o.id,
            id,
            r.enrollment,
            (r.verified == Some(true)).then_some(by.as_str()),
        )
        .await?,
    ))
}

async fn delete_domain(
    State(s): State<AuthState>,
    Path((slug, org, id)): Path<(String, String, Uuid)>,
) -> Result<StatusCode> {
    let (_, o) = project_org(&s, &slug, &org).await?;
    orgs::delete_domain(&s.db, o.id, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

// --- roles and permissions -----------------------------------------------------------------------

async fn roles(State(s): State<AuthState>, Path(slug): Path<String>) -> Result<Json<AuthRoles>> {
    let p = crate::project(&s.db, &slug).await?;
    let settings = crate::settings::get(&s.db, p.id).await?;
    Ok(Json(code::with(&s.db, p.id, &settings.orgs).await?))
}

async fn create_role(
    State(s): State<AuthState>,
    Path(slug): Path<String>,
    Extension(who): Extension<Principal>,
    Json(r): Json<SaveAuthRole>,
) -> Result<(StatusCode, Json<AuthRole>)> {
    let p = crate::project(&s.db, &slug).await?;
    let settings = crate::settings::get(&s.db, p.id).await?;
    let key = r.key.clone();
    Ok((
        StatusCode::CREATED,
        Json(orgs::save_role(&s.db, p.id, &key, r, true, &settings.orgs, &who.actor()).await?),
    ))
}

async fn update_role(
    State(s): State<AuthState>,
    Path((slug, key)): Path<(String, String)>,
    Extension(who): Extension<Principal>,
    Json(r): Json<SaveAuthRole>,
) -> Result<Json<AuthRole>> {
    let p = crate::project(&s.db, &slug).await?;
    let settings = crate::settings::get(&s.db, p.id).await?;
    Ok(Json(
        orgs::save_role(&s.db, p.id, &key, r, false, &settings.orgs, &who.actor()).await?,
    ))
}

#[derive(Deserialize)]
struct DeleteRoleQuery {
    move_to: Option<String>,
}

async fn delete_role(
    State(s): State<AuthState>,
    Path((slug, key)): Path<(String, String)>,
    Query(q): Query<DeleteRoleQuery>,
) -> Result<StatusCode> {
    let p = crate::project(&s.db, &slug).await?;
    let settings = crate::settings::get(&s.db, p.id).await?;
    orgs::delete_role(&s.db, p.id, &key, q.move_to.as_deref(), &settings.orgs).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn create_permission(
    State(s): State<AuthState>,
    Path(slug): Path<String>,
    Json(r): Json<CreateAuthPermission>,
) -> Result<(StatusCode, Json<AuthPermission>)> {
    let p = crate::project(&s.db, &slug).await?;
    let settings = crate::settings::get(&s.db, p.id).await?;
    Ok((
        StatusCode::CREATED,
        Json(orgs::create_permission(&s.db, p.id, r, &settings.orgs).await?),
    ))
}

async fn role_changes(
    State(s): State<AuthState>,
    Path(slug): Path<String>,
) -> Result<Json<Vec<AuthRoleChange>>> {
    let p = crate::project(&s.db, &slug).await?;
    Ok(Json(orgs::role_changes(&s.db, p.id).await?))
}

/// What organization roles would get and lose if the code in production decided.
async fn changes_from_code(
    State(s): State<AuthState>,
    Path(slug): Path<String>,
) -> Result<Json<Vec<AuthRoleDiff>>> {
    let p = crate::project(&s.db, &slug).await?;
    let settings = crate::settings::get(&s.db, p.id).await?;
    let would = code::preview(&s.db, p.id, &settings.orgs, None).await?;
    Ok(Json(would.map(|w| w.changes).unwrap_or_default()))
}

async fn save_role_changes(
    State(s): State<AuthState>,
    Path(slug): Path<String>,
    Extension(who): Extension<Principal>,
    Json(r): Json<SaveAuthRolePermissions>,
) -> Result<Json<Option<AuthRoleChange>>> {
    let p = crate::project(&s.db, &slug).await?;
    let settings = crate::settings::get(&s.db, p.id).await?;
    Ok(Json(
        orgs::save_permissions(&s.db, p.id, r.roles, &settings.orgs, &who.actor()).await?,
    ))
}

async fn undo_role_change(
    State(s): State<AuthState>,
    Path((slug, id)): Path<(String, Uuid)>,
    Extension(who): Extension<Principal>,
) -> Result<Json<AuthRoles>> {
    let p = crate::project(&s.db, &slug).await?;
    let settings = crate::settings::get(&s.db, p.id).await?;
    orgs::undo_role_change(&s.db, p.id, id, &settings.orgs, &who.actor()).await?;
    Ok(Json(code::with(&s.db, p.id, &settings.orgs).await?))
}

async fn delete_permission(
    State(s): State<AuthState>,
    Path((slug, key)): Path<(String, String)>,
    Extension(who): Extension<Principal>,
) -> Result<StatusCode> {
    let p = crate::project(&s.db, &slug).await?;
    orgs::delete_permission(&s.db, p.id, &key, &who.actor()).await?;
    Ok(StatusCode::NO_CONTENT)
}
