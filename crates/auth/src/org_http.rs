//! Organizations in the auth API a project's apps call (`/auth/v1/{project}/…`), each call with
//! the publishable key and the person's access token:
//!
//! ```text
//! GET    user/orgs                       the person's organizations, role and permissions in each
//! POST   orgs                            make one (they get the creator role)
//! GET    orgs/{org}                      one of theirs; PATCH (sys:profile:manage), DELETE (sys:profile:delete)
//! GET    orgs/{org}/members              sys:members:read
//! PATCH  orgs/{org}/members/{user}       a member's role (sys:members:manage)
//! DELETE orgs/{org}/members/{user}       take someone out (sys:members:manage), or leave (themselves)
//! GET    orgs/{org}/invitations          pending ones (sys:members:manage); POST invites by email
//! DELETE orgs/{org}/invitations/{id}     revoke one
//! GET    orgs/{org}/domains              sys:domains:read; POST, PATCH, DELETE: sys:domains:manage
//! POST   orgs/{org}/domains/{id}/verify  an email at the domain: send a code, then check it
//! POST   session/org                     the session's active organization → a new access token
//! GET    user/invitations                pending invitations to the person's confirmed email
//! POST   user/invitations/{id}/accept    take one
//! POST   invitations/accept              an emailed invitation's token → member, and signed in
//! GET    roles                           the project's roles and permissions
//! ```
//!
//! With organizations off in the project's settings, every call answers 403.

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{delete, get, patch, post};
use axum::{Json, Router};
use floor::api::{
    AcceptAuthInvitation, AcceptedAuthInvitation, AddAuthOrgDomain, AuthAccessToken, AuthMember,
    AuthMembership, AuthOrg, AuthOrgDomain, AuthOrgInvitation, AuthRoles, AuthSettings, Channel,
    CreateAuthOrg, InviteAuthMember, InvitedAuthMember, SetActiveAuthOrg, UpdateAuthMember,
    UpdateAuthOrg, UpdateAuthOrgDomain, VerifyAuthOrgDomain,
};
use floor_core::{Error, Result};
use subtle::ConstantTimeEq;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::http::{KeyQuery, bearer, open};
use crate::orgs::{self, OrgRow};
use crate::send::{Kind, Message};
use crate::sessions::{self, Client};
use crate::users::{self, Ident, New, Row};
use crate::{AuthState, Project, flows};

pub fn routes() -> Router<AuthState> {
    Router::new()
        .route("/auth/v1/{project}/user/orgs", get(my_orgs))
        .route("/auth/v1/{project}/orgs", post(create))
        .route(
            "/auth/v1/{project}/orgs/{org}",
            get(one).patch(update).delete(remove),
        )
        .route("/auth/v1/{project}/orgs/{org}/members", get(members))
        .route(
            "/auth/v1/{project}/orgs/{org}/members/{user}",
            patch(update_member).delete(remove_member),
        )
        .route(
            "/auth/v1/{project}/orgs/{org}/invitations",
            get(invitations).post(invite),
        )
        .route(
            "/auth/v1/{project}/orgs/{org}/invitations/{id}",
            delete(revoke),
        )
        .route(
            "/auth/v1/{project}/orgs/{org}/domains",
            get(domains).post(add_domain),
        )
        .route(
            "/auth/v1/{project}/orgs/{org}/domains/{id}",
            patch(update_domain).delete(delete_domain),
        )
        .route(
            "/auth/v1/{project}/orgs/{org}/domains/{id}/verify",
            post(verify_domain),
        )
        .route("/auth/v1/{project}/session/org", post(set_active))
        .route("/auth/v1/{project}/user/invitations", get(my_invitations))
        .route(
            "/auth/v1/{project}/user/invitations/{id}/accept",
            post(accept_mine),
        )
        .route("/auth/v1/{project}/invitations/accept", post(accept_link))
        .route("/auth/v1/{project}/roles", get(roles))
}

/// A signed-in person calling about organizations, in a project that has them on.
struct Caller {
    project: Project,
    settings: AuthSettings,
    user: Row,
    session: Uuid,
}

async fn signed_in(s: &AuthState, slug: &str, headers: &HeaderMap, q: &KeyQuery) -> Result<Caller> {
    let (project, _) = open(s, slug, headers, q).await?;
    let (user, session) = sessions::caller(s, &project, bearer(headers)?).await?;
    let settings = crate::settings::get(&s.db, project.id).await?;
    if !settings.orgs.on {
        return Err(orgs::off());
    }
    Ok(Caller {
        project,
        settings,
        user,
        session,
    })
}

/// One of the caller's organizations, if their role there allows `perm` (404 if they aren't in
/// it, so others can't tell it exists).
async fn theirs(s: &AuthState, c: &Caller, org: &str, perm: Option<&str>) -> Result<OrgRow> {
    let o = orgs::org(&s.db, c.project.id, org).await?;
    orgs::require(&s.db, o.id, c.user.id, perm).await?;
    Ok(o)
}

fn backend_only() -> Error {
    Error::forbidden("metadata and member limits are set by the backend or the console")
}

/// How the caller signs off what they send: their name, else their email.
fn by(user: &Row) -> String {
    if user.name.is_empty() {
        user.email
            .clone()
            .or_else(|| user.username.clone())
            .unwrap_or_else(|| user.id.to_string())
    } else {
        user.name.clone()
    }
}

fn domains_on(c: &Caller) -> Result<()> {
    if c.settings.orgs.domains {
        Ok(())
    } else {
        Err(Error::forbidden(
            "verified domains are off for this project's organizations",
        ))
    }
}

// --- organizations -------------------------------------------------------------------------------

async fn my_orgs(
    State(s): State<AuthState>,
    Path(slug): Path<String>,
    Query(q): Query<KeyQuery>,
    headers: HeaderMap,
) -> Result<Json<Vec<AuthMembership>>> {
    let c = signed_in(&s, &slug, &headers, &q).await?;
    Ok(Json(
        orgs::memberships(&s.db, c.project.id, c.user.id, false).await?,
    ))
}

async fn create(
    State(s): State<AuthState>,
    Path(slug): Path<String>,
    Query(q): Query<KeyQuery>,
    headers: HeaderMap,
    Json(mut r): Json<CreateAuthOrg>,
) -> Result<(StatusCode, Json<AuthMembership>)> {
    let c = signed_in(&s, &slug, &headers, &q).await?;
    let o = &c.settings.orgs;
    if !o.allow_create {
        return Err(Error::forbidden(format!(
            "people can't make a {} here; ask an admin",
            o.noun.word()
        )));
    }
    if r.public_metadata.is_some() || r.private_metadata.is_some() || r.max_members.is_some() {
        return Err(backend_only());
    }
    if let Some(max) = o.max_created
        && orgs::made_by(&s.db, c.user.id).await? >= i64::from(max)
    {
        return Err(Error::forbidden(format!(
            "you can make at most {max} of them"
        )));
    }
    r.owner = Some(c.user.id);
    let org = orgs::create(&s.db, c.project.id, o, r, "app").await?;
    crate::event(
        &s.db,
        c.project.id,
        Some(c.user.id),
        "org_created",
        &org.slug,
        None,
    )
    .await;
    let m = orgs::membership(&s.db, c.project.id, org.id, c.user.id, false)
        .await?
        .ok_or_else(|| Error::not_found("no such membership"))?;
    Ok((StatusCode::CREATED, Json(m)))
}

async fn one(
    State(s): State<AuthState>,
    Path((slug, org)): Path<(String, String)>,
    Query(q): Query<KeyQuery>,
    headers: HeaderMap,
) -> Result<Json<AuthOrg>> {
    let c = signed_in(&s, &slug, &headers, &q).await?;
    Ok(Json(theirs(&s, &c, &org, None).await?.org(false)))
}

async fn update(
    State(s): State<AuthState>,
    Path((slug, org)): Path<(String, String)>,
    Query(q): Query<KeyQuery>,
    headers: HeaderMap,
    Json(r): Json<UpdateAuthOrg>,
) -> Result<Json<AuthOrg>> {
    let c = signed_in(&s, &slug, &headers, &q).await?;
    let o = theirs(&s, &c, &org, Some(orgs::MANAGE_ORG)).await?;
    if r.public_metadata.is_some() || r.private_metadata.is_some() || r.max_members.is_some() {
        return Err(backend_only());
    }
    Ok(Json(
        orgs::update(&s.db, c.project.id, o.id, r).await?.org(false),
    ))
}

async fn remove(
    State(s): State<AuthState>,
    Path((slug, org)): Path<(String, String)>,
    Query(q): Query<KeyQuery>,
    headers: HeaderMap,
) -> Result<StatusCode> {
    let c = signed_in(&s, &slug, &headers, &q).await?;
    let o = theirs(&s, &c, &org, Some(orgs::DELETE_ORG)).await?;
    orgs::delete(&s.db, c.project.id, o.id).await?;
    crate::event(
        &s.db,
        c.project.id,
        Some(c.user.id),
        "org_deleted",
        &o.slug,
        None,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

// --- members -------------------------------------------------------------------------------------

async fn members(
    State(s): State<AuthState>,
    Path((slug, org)): Path<(String, String)>,
    Query(q): Query<KeyQuery>,
    headers: HeaderMap,
) -> Result<Json<Vec<AuthMember>>> {
    let c = signed_in(&s, &slug, &headers, &q).await?;
    let o = theirs(&s, &c, &org, Some(orgs::READ_MEMBERS)).await?;
    Ok(Json(
        orgs::members(&s.db, c.project.id, o.id, false, false).await?,
    ))
}

async fn update_member(
    State(s): State<AuthState>,
    Path((slug, org, user)): Path<(String, String, Uuid)>,
    Query(q): Query<KeyQuery>,
    headers: HeaderMap,
    Json(r): Json<UpdateAuthMember>,
) -> Result<Json<AuthMember>> {
    let c = signed_in(&s, &slug, &headers, &q).await?;
    let o = theirs(&s, &c, &org, Some(orgs::MANAGE_MEMBERS)).await?;
    if r.public_metadata.is_some() || r.private_metadata.is_some() {
        return Err(backend_only());
    }
    let mut m = orgs::update_member(&s.db, c.project.id, o.id, user, r, true).await?;
    m.private_metadata = None;
    Ok(Json(m))
}

async fn remove_member(
    State(s): State<AuthState>,
    Path((slug, org, user)): Path<(String, String, Uuid)>,
    Query(q): Query<KeyQuery>,
    headers: HeaderMap,
) -> Result<StatusCode> {
    let c = signed_in(&s, &slug, &headers, &q).await?;
    // Anyone may leave; taking someone else out needs sys:members:manage.
    let perm = (user != c.user.id).then_some(orgs::MANAGE_MEMBERS);
    let o = theirs(&s, &c, &org, perm).await?;
    orgs::remove_member(&s.db, c.project.id, o.id, user, true).await?;
    crate::event(
        &s.db,
        c.project.id,
        Some(user),
        if user == c.user.id {
            "org_left"
        } else {
            "org_removed"
        },
        &o.slug,
        None,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

// --- invitations ---------------------------------------------------------------------------------

async fn invitations(
    State(s): State<AuthState>,
    Path((slug, org)): Path<(String, String)>,
    Query(q): Query<KeyQuery>,
    headers: HeaderMap,
) -> Result<Json<Vec<AuthOrgInvitation>>> {
    let c = signed_in(&s, &slug, &headers, &q).await?;
    let o = theirs(&s, &c, &org, Some(orgs::MANAGE_MEMBERS)).await?;
    Ok(Json(
        orgs::invitations(&s.db, c.project.id, o.id, false).await?,
    ))
}

/// Makes an invitation and emails it (unless `send` is off). The answer carries the link only
/// for `with_url` callers (the console and the backend): from the app, a link could be used to
/// sign in as the person invited.
pub(crate) async fn send_invitation(
    s: &AuthState,
    project: &Project,
    settings: &AuthSettings,
    o: &OrgRow,
    r: InviteAuthMember,
    invited_by: &str,
    with_url: bool,
) -> Result<InvitedAuthMember> {
    let email = users::email(&r.email)?;
    // Where the link goes, before anything is made. With no redirect URL yet, the email asks
    // them to sign in and accept instead (unless the caller wanted the link).
    let base = match flows::redirect(s, project, r.redirect_to.as_deref()).await {
        Ok(b) => Some(b),
        Err(e) if r.redirect_to.is_some() || (with_url && !r.send) => return Err(e),
        Err(_) => None,
    };
    let (invitation, token) = orgs::new_invitation(
        &s.db,
        project.id,
        &settings.orgs,
        o,
        orgs::NewInvitation {
            email: &email,
            role: r.role.as_deref(),
            by: invited_by,
            days: settings.invite_days,
            with_link: true,
        },
    )
    .await?;
    let url = match (&base, &token) {
        (Some(b), Some(t)) => Some(flows::link(b, "org_invite", t)),
        _ => None,
    };
    if r.send {
        let sent = crate::send::send(
            s,
            project,
            Message {
                kind: Kind::OrgInvite,
                channel: Channel::Email,
                to: &email,
                name: "",
                code: None,
                link: url.as_deref(),
                org: Some(&o.name),
            },
        )
        .await;
        if let Err(e) = sent {
            // Nobody got it: take it back so the list shows only invitations people have.
            orgs::revoke_invitation(&s.db, project.id, o.id, invitation.id).await?;
            return Err(e);
        }
    }
    crate::event(
        &s.db,
        project.id,
        None,
        "org_invited",
        &format!("{email} to {}", o.slug),
        None,
    )
    .await;
    Ok(InvitedAuthMember {
        invitation,
        url: if with_url { url } else { None },
    })
}

async fn invite(
    State(s): State<AuthState>,
    Path((slug, org)): Path<(String, String)>,
    Query(q): Query<KeyQuery>,
    headers: HeaderMap,
    Json(r): Json<InviteAuthMember>,
) -> Result<(StatusCode, Json<InvitedAuthMember>)> {
    let c = signed_in(&s, &slug, &headers, &q).await?;
    let o = theirs(&s, &c, &org, Some(orgs::MANAGE_MEMBERS)).await?;
    let done = send_invitation(&s, &c.project, &c.settings, &o, r, &by(&c.user), false).await?;
    Ok((StatusCode::CREATED, Json(done)))
}

async fn revoke(
    State(s): State<AuthState>,
    Path((slug, org, id)): Path<(String, String, Uuid)>,
    Query(q): Query<KeyQuery>,
    headers: HeaderMap,
) -> Result<StatusCode> {
    let c = signed_in(&s, &slug, &headers, &q).await?;
    let o = theirs(&s, &c, &org, Some(orgs::MANAGE_MEMBERS)).await?;
    orgs::revoke_invitation(&s.db, c.project.id, o.id, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn my_invitations(
    State(s): State<AuthState>,
    Path(slug): Path<String>,
    Query(q): Query<KeyQuery>,
    headers: HeaderMap,
) -> Result<Json<Vec<AuthOrgInvitation>>> {
    let c = signed_in(&s, &slug, &headers, &q).await?;
    // Only to an address they've proved is theirs.
    let Some(email) = c
        .user
        .email
        .as_deref()
        .filter(|_| c.user.email_confirmed_at.is_some())
    else {
        return Ok(Json(Vec::new()));
    };
    Ok(Json(
        orgs::invitations_for(&s.db, c.project.id, email).await?,
    ))
}

async fn accept_mine(
    State(s): State<AuthState>,
    Path((slug, id)): Path<(String, Uuid)>,
    Query(q): Query<KeyQuery>,
    headers: HeaderMap,
) -> Result<Json<AuthMembership>> {
    let c = signed_in(&s, &slug, &headers, &q).await?;
    let m = orgs::accept(&s.db, c.project.id, &c.settings.orgs, id, &c.user).await?;
    crate::event(
        &s.db,
        c.project.id,
        Some(c.user.id),
        "org_joined",
        &m.org.slug,
        None,
    )
    .await;
    Ok(Json(m))
}

/// An emailed invitation's link: the link proves the address, so the person is signed in (an
/// account is made for them if they have none, whatever the sign-up mode) and joins.
pub async fn accept_by_token(
    s: &AuthState,
    project: &Project,
    r: AcceptAuthInvitation,
    client: &Client,
) -> Result<AcceptedAuthInvitation> {
    let settings = crate::settings::get(&s.db, project.id).await?;
    if !settings.orgs.on {
        return Err(orgs::off());
    }
    let (id, org_id, email, _) = orgs::by_token(&s.db, project.id, r.token.trim()).await?;
    let m = &settings.methods;
    let name = r.name.as_deref().map(users::name).transpose()?;
    let given = r.password.as_deref().filter(|p| !p.is_empty());
    let user = match users::find(&s.db, project.id, Ident::Email(&email)).await? {
        Some(u) if u.status == "disabled" => {
            return Err(Error::forbidden("this account is disabled"));
        }
        Some(u) => {
            if u.status == "invited" || u.password_hash.is_none() {
                // Someone invited to the project too, or without a password yet: one may be set.
                let hash = match given {
                    Some(p) => Some(flows::check_password(s, &settings, p).await?),
                    None if m.email_password.on
                        && u.password_hash.is_none()
                        && !m.email_code.on =>
                    {
                        return Err(Error::invalid("choose a password"));
                    }
                    None => None,
                };
                sqlx::query(
                    "UPDATE auth.users SET status = 'active',
                            password_hash = coalesce($2, password_hash), name = coalesce($3, name),
                            updated_at = now()
                      WHERE id = $1",
                )
                .bind(u.id)
                .bind(hash)
                .bind(&name)
                .execute(&s.db)
                .await?;
            }
            u
        }
        None => {
            let hash = match given {
                Some(p) => Some(flows::check_password(s, &settings, p).await?),
                None if m.email_password.on && !m.email_code.on => {
                    return Err(Error::invalid("choose a password"));
                }
                None => None,
            };
            let u = users::insert(
                &s.db,
                project.id,
                New {
                    email: Some(email.clone()),
                    username: None,
                    phone: None,
                    name: name.clone().unwrap_or_default(),
                    org: None,
                    role: settings.signup_role.clone(),
                    status: "active",
                    password_hash: hash,
                    email_confirmed: true,
                    phone_confirmed: false,
                    created_by: "org_invite".into(),
                },
            )
            .await?;
            crate::event(
                &s.db,
                project.id,
                Some(u.id),
                "created",
                "org_invite",
                client.ip.as_deref(),
            )
            .await;
            u
        }
    };
    sqlx::query(
        "UPDATE auth.users SET email_confirmed_at = coalesce(email_confirmed_at, now()) WHERE id = $1",
    )
    .bind(user.id)
    .execute(&s.db)
    .await?;
    let user = users::by_id(&s.db, project.id, user.id).await?;
    let membership = orgs::accept(&s.db, project.id, &settings.orgs, id, &user).await?;
    // The new session starts in the organization they just joined.
    sqlx::query("UPDATE auth.users SET last_org_id = $2 WHERE id = $1")
        .bind(user.id)
        .bind(org_id)
        .execute(&s.db)
        .await?;
    crate::event(
        &s.db,
        project.id,
        Some(user.id),
        "org_joined",
        &membership.org.slug,
        client.ip.as_deref(),
    )
    .await;
    let method = if user.password_hash.is_some() {
        "email_password"
    } else {
        "email_code"
    };
    let session = sessions::issue(s, project, &user, method, client).await?;
    Ok(AcceptedAuthInvitation {
        membership,
        session: Some(session),
    })
}

async fn accept_link(
    State(s): State<AuthState>,
    Path(slug): Path<String>,
    Query(q): Query<KeyQuery>,
    headers: HeaderMap,
    Json(r): Json<AcceptAuthInvitation>,
) -> Result<Json<AcceptedAuthInvitation>> {
    let (project, client) = open(&s, &slug, &headers, &q).await?;
    Ok(Json(accept_by_token(&s, &project, r, &client).await?))
}

// --- domains -------------------------------------------------------------------------------------

async fn domains(
    State(s): State<AuthState>,
    Path((slug, org)): Path<(String, String)>,
    Query(q): Query<KeyQuery>,
    headers: HeaderMap,
) -> Result<Json<Vec<AuthOrgDomain>>> {
    let c = signed_in(&s, &slug, &headers, &q).await?;
    domains_on(&c)?;
    let o = theirs(&s, &c, &org, Some(orgs::READ_DOMAINS)).await?;
    Ok(Json(orgs::domains(&s.db, o.id).await?))
}

async fn add_domain(
    State(s): State<AuthState>,
    Path((slug, org)): Path<(String, String)>,
    Query(q): Query<KeyQuery>,
    headers: HeaderMap,
    Json(r): Json<AddAuthOrgDomain>,
) -> Result<(StatusCode, Json<AuthOrgDomain>)> {
    let c = signed_in(&s, &slug, &headers, &q).await?;
    domains_on(&c)?;
    let o = theirs(&s, &c, &org, Some(orgs::MANAGE_DOMAINS)).await?;
    if r.verified {
        return Err(Error::forbidden(
            "verify a domain with a code sent to an address at it",
        ));
    }
    let d = orgs::add_domain(&s.db, c.project.id, o.id, &r.domain, r.enrollment, None).await?;
    Ok((StatusCode::CREATED, Json(d)))
}

async fn update_domain(
    State(s): State<AuthState>,
    Path((slug, org, id)): Path<(String, String, Uuid)>,
    Query(q): Query<KeyQuery>,
    headers: HeaderMap,
    Json(r): Json<UpdateAuthOrgDomain>,
) -> Result<Json<AuthOrgDomain>> {
    let c = signed_in(&s, &slug, &headers, &q).await?;
    domains_on(&c)?;
    let o = theirs(&s, &c, &org, Some(orgs::MANAGE_DOMAINS)).await?;
    if r.verified.is_some() {
        return Err(Error::forbidden(
            "verify a domain with a code sent to an address at it",
        ));
    }
    Ok(Json(
        orgs::update_domain(&s.db, o.id, id, r.enrollment, None).await?,
    ))
}

async fn delete_domain(
    State(s): State<AuthState>,
    Path((slug, org, id)): Path<(String, String, Uuid)>,
    Query(q): Query<KeyQuery>,
    headers: HeaderMap,
) -> Result<StatusCode> {
    let c = signed_in(&s, &slug, &headers, &q).await?;
    domains_on(&c)?;
    let o = theirs(&s, &c, &org, Some(orgs::MANAGE_DOMAINS)).await?;
    orgs::delete_domain(&s.db, o.id, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// A domain code's challenge: (id, code hash, tries).
type DomainCodeRow = (Uuid, Option<Vec<u8>>, i32);

/// Proves a domain: without `code`, sends one to `email` (an address at the domain); with it,
/// checks it and marks the domain verified.
async fn verify_domain(
    State(s): State<AuthState>,
    Path((slug, org, id)): Path<(String, String, Uuid)>,
    Query(q): Query<KeyQuery>,
    headers: HeaderMap,
    Json(r): Json<VerifyAuthOrgDomain>,
) -> Result<Json<AuthOrgDomain>> {
    let c = signed_in(&s, &slug, &headers, &q).await?;
    domains_on(&c)?;
    let o = theirs(&s, &c, &org, Some(orgs::MANAGE_DOMAINS)).await?;
    let d = orgs::domain_by_id(&s.db, o.id, id).await?;
    if d.verified {
        return Ok(Json(d));
    }
    let email = users::email(&r.email)?;
    if email.rsplit_once('@').map(|(_, at)| at) != Some(d.domain.as_str()) {
        return Err(Error::invalid(format!(
            "use an email address at {}",
            d.domain
        )));
    }
    // The code is tied to this domain and address.
    let destination = format!("{}:{email}", d.id);
    let Some(code) = r.code.as_deref().map(str::trim).filter(|c| !c.is_empty()) else {
        s.limits.take(
            &format!("{}:{email}", c.project.id),
            crate::limits::CODES_PER_HOUR,
            std::time::Duration::from_secs(3600),
            "codes",
        )?;
        let code = flows::random_code()?;
        sqlx::query(
            "INSERT INTO auth.challenges (id, project_id, user_id, purpose, channel, destination,
                    code_hash, created_by, expires_at)
             VALUES ($1, $2, $3, 'domain', 'email', $4, $5, $6, $7)",
        )
        .bind(Uuid::now_v7())
        .bind(c.project.id)
        .bind(c.user.id)
        .bind(&destination)
        .bind(flows::code_hash(c.project.id, &destination, &code))
        .bind(c.user.id.to_string())
        .bind(OffsetDateTime::now_utc() + Duration::minutes(flows::CODE_MINUTES))
        .execute(&s.db)
        .await?;
        crate::send::send(
            &s,
            &c.project,
            Message {
                kind: Kind::DomainCode,
                channel: Channel::Email,
                to: &email,
                name: "",
                code: Some(&code),
                link: None,
                org: Some(&o.name),
            },
        )
        .await?;
        return Ok(Json(d));
    };
    let wrong = || Error::invalid("that code isn't right, or it has expired; ask for a new one");
    let latest: Option<DomainCodeRow> = sqlx::query_as(
        "SELECT id, code_hash, tries FROM auth.challenges
          WHERE project_id = $1 AND destination = $2 AND purpose = 'domain'
            AND used_at IS NULL AND expires_at > now()
          ORDER BY created_at DESC LIMIT 1",
    )
    .bind(c.project.id)
    .bind(&destination)
    .fetch_optional(&s.db)
    .await?;
    let Some((challenge, Some(hash), tries)) = latest else {
        return Err(wrong());
    };
    if tries >= flows::CODE_TRIES {
        return Err(wrong());
    }
    let given = flows::code_hash(c.project.id, &destination, code);
    if !bool::from(given.ct_eq(&hash)) {
        sqlx::query("UPDATE auth.challenges SET tries = tries + 1 WHERE id = $1")
            .bind(challenge)
            .execute(&s.db)
            .await?;
        return Err(wrong());
    }
    let used =
        sqlx::query("UPDATE auth.challenges SET used_at = now() WHERE id = $1 AND used_at IS NULL")
            .bind(challenge)
            .execute(&s.db)
            .await?;
    if used.rows_affected() == 0 {
        return Err(wrong());
    }
    let d = orgs::update_domain(&s.db, o.id, id, None, Some(&format!("email:{email}"))).await?;
    crate::event(
        &s.db,
        c.project.id,
        Some(c.user.id),
        "org_domain_verified",
        &format!("{} for {}", d.domain, o.slug),
        None,
    )
    .await;
    Ok(Json(d))
}

// --- the active organization and roles -------------------------------------------------------------

async fn set_active(
    State(s): State<AuthState>,
    Path(slug): Path<String>,
    Query(q): Query<KeyQuery>,
    headers: HeaderMap,
    Json(r): Json<SetActiveAuthOrg>,
) -> Result<Json<AuthAccessToken>> {
    let c = signed_in(&s, &slug, &headers, &q).await?;
    Ok(Json(
        sessions::switch_org(&s, &c.project, &c.user, c.session, r.org.as_deref()).await?,
    ))
}

async fn roles(
    State(s): State<AuthState>,
    Path(slug): Path<String>,
    Query(q): Query<KeyQuery>,
    headers: HeaderMap,
) -> Result<Json<AuthRoles>> {
    let c = signed_in(&s, &slug, &headers, &q).await?;
    let mut r = orgs::roles(&s.db, c.project.id, &c.settings.orgs).await?;
    // How many hold each role is the console's business.
    for role in &mut r.roles {
        role.members = 0;
        role.orgs = 0;
    }
    Ok(Json(r))
}
