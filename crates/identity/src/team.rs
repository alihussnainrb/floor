//! A customer's team: who's in it and what they may do. Everyone in the team sees its people;
//! owners invite, change roles and remove. An invite is an account (a customer, `invited`) in the
//! team, and a one-time link to `/onboard`, where they pick how to sign in.
//!
//! - `GET /team`: the team and its people;
//! - `POST /team`: make a team (someone new, from their early-access link);
//! - `POST /team/members`: invite someone (owners);
//! - `PATCH /team/members/{id}`: change their role (owners);
//! - `DELETE /team/members/{id}`: take them out (owners);
//! - `POST /team/members/{id}/resend`: a new link for someone who hasn't used theirs (owners).

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, patch, post};
use axum::{Extension, Json, Router};
use floor_core::{Error, Result};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::auth::Principal;
use crate::early_access::{ONBOARD_DAYS, create_team, new_onboard_link, send};
use crate::{IdentityState, events, sessions, validate};

pub fn router(state: IdentityState) -> Router {
    Router::new()
        .route("/team", get(team).post(create_team))
        .route("/team/members", post(invite))
        .route("/team/members/{id}", patch(set_role).delete(remove))
        .route("/team/members/{id}/resend", post(resend))
        .with_state(state)
}

const ROLES: [&str; 2] = ["owner", "developer"];

#[derive(Serialize, sqlx::FromRow)]
pub struct Member {
    pub id: Uuid,
    pub name: String,
    pub email: String,
    /// `owner` or `developer`.
    pub role: String,
    /// `invited` until they use their link, then `active`.
    pub status: String,
    #[serde(with = "time::serde::rfc3339::option")]
    pub last_sign_in_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

#[derive(Serialize)]
pub struct Team {
    pub slug: String,
    pub name: String,
    /// The caller's own role.
    pub role: String,
    pub you: Uuid,
    pub members: Vec<Member>,
}

/// The caller's team and role. Only customers have one here.
struct Caller {
    user_id: Uuid,
    email: String,
    org_id: Uuid,
    role: String,
}

async fn caller(s: &IdentityState, p: &Principal) -> Result<Caller> {
    let Principal::Member {
        user_id,
        email,
        org_id,
        ..
    } = p
    else {
        return Err(Error::invalid(
            "this is for a customer's team; super admins manage teams from Accounts › Teams",
        ));
    };
    let Some(org_id) = org_id else {
        return Err(Error::conflict("you aren't in a team yet: make one first"));
    };
    let role: Option<String> =
        sqlx::query_scalar("SELECT team_role FROM identity.users WHERE id = $1")
            .bind(user_id)
            .fetch_one(&s.db)
            .await?;
    Ok(Caller {
        user_id: *user_id,
        email: email.clone(),
        org_id: *org_id,
        role: role.unwrap_or_else(|| "developer".into()),
    })
}

/// Whether the caller may do what a team leaves to its owners: an owner of the team, a super user
/// or the admin token.
pub async fn is_owner(db: &sqlx::PgPool, p: &Principal) -> Result<bool> {
    Ok(match p {
        Principal::AdminToken | Principal::Operator { .. } => true,
        Principal::Member { user_id, .. } => {
            let role: Option<String> =
                sqlx::query_scalar("SELECT team_role FROM identity.users WHERE id = $1")
                    .bind(user_id)
                    .fetch_optional(db)
                    .await?
                    .flatten();
            role.as_deref() == Some("owner")
        }
        _ => false,
    })
}

fn owner(c: &Caller) -> Result<()> {
    if c.role == "owner" {
        Ok(())
    } else {
        Err(Error::forbidden(
            "only your team's owners can change who's in it; ask one of them",
        ))
    }
}

async fn members(db: &sqlx::PgPool, org_id: Uuid) -> Result<Vec<Member>> {
    Ok(sqlx::query_as(
        "SELECT id, name, email, COALESCE(team_role, 'developer') AS role, status,
                last_sign_in_at, created_at
           FROM identity.users
          WHERE org_id = $1 AND customer AND status <> 'disabled'
          ORDER BY (team_role = 'owner') DESC, name",
    )
    .bind(org_id)
    .fetch_all(db)
    .await?)
}

async fn member(db: &sqlx::PgPool, org_id: Uuid, id: Uuid) -> Result<Member> {
    sqlx::query_as(
        "SELECT id, name, email, COALESCE(team_role, 'developer') AS role, status,
                last_sign_in_at, created_at
           FROM identity.users
          WHERE id = $1 AND org_id = $2 AND customer AND status <> 'disabled'",
    )
    .bind(id)
    .bind(org_id)
    .fetch_optional(db)
    .await?
    .ok_or_else(|| Error::not_found("no such person in your team"))
}

async fn team(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
) -> Result<Json<Team>> {
    let c = caller(&s, &p).await?;
    let (slug, name): (String, String) =
        sqlx::query_as("SELECT slug, name FROM identity.orgs WHERE id = $1")
            .bind(c.org_id)
            .fetch_one(&s.db)
            .await?;
    Ok(Json(Team {
        slug,
        name,
        role: c.role,
        you: c.user_id,
        members: members(&s.db, c.org_id).await?,
    }))
}

#[derive(Deserialize)]
struct Invite {
    email: String,
    #[serde(default)]
    name: String,
    #[serde(default = "developer")]
    role: String,
}

fn developer() -> String {
    "developer".into()
}

#[derive(Serialize)]
struct Invited {
    member: Member,
    /// Whether the link went out by email.
    emailed: bool,
    /// The link, when it couldn't be emailed, for the owner to send themselves.
    #[serde(skip_serializing_if = "Option::is_none")]
    link: Option<String>,
}

fn role_ok(role: &str) -> Result<()> {
    if ROLES.contains(&role) {
        Ok(())
    } else {
        Err(Error::invalid("a role is owner or developer"))
    }
}

async fn invite(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    headers: HeaderMap,
    Json(body): Json<Invite>,
) -> Result<(StatusCode, Json<Invited>)> {
    let c = caller(&s, &p).await?;
    owner(&c)?;
    let email = body.email.trim().to_ascii_lowercase();
    validate::email(&email)?;
    let name = match body.name.trim() {
        "" => email.split('@').next().unwrap_or_default().to_owned(),
        n => {
            validate::person_name(n)?;
            n.to_owned()
        }
    };
    role_ok(&body.role)?;

    let mut tx = s.db.begin().await?;
    // Someone taken out of this team before comes back; anyone else with an account doesn't.
    let existing: Option<(Uuid, Option<Uuid>, String, bool)> = sqlx::query_as(
        "SELECT id, org_id, status, customer FROM identity.users WHERE lower(email) = $1 FOR UPDATE",
    )
    .bind(&email)
    .fetch_optional(&mut *tx)
    .await?;
    let user_id = match existing {
        Some((id, Some(org), status, true)) if org == c.org_id && status == "disabled" => {
            sqlx::query(
                "UPDATE identity.users SET status = 'invited', team_role = $2, name = $3,
                        updated_at = now()
                  WHERE id = $1",
            )
            .bind(id)
            .bind(&body.role)
            .bind(&name)
            .execute(&mut *tx)
            .await?;
            id
        }
        Some((_, Some(org), _, true)) if org == c.org_id => {
            return Err(Error::conflict(format!("{email} is in your team already")));
        }
        Some(_) => {
            return Err(Error::conflict(format!(
                "{email} already has a Floor account in another team, so it can't join yours"
            )));
        }
        None => {
            let id = Uuid::now_v7();
            sqlx::query(
                "INSERT INTO identity.users (id, email, name, customer, status, org_id, team_role)
                 VALUES ($1, $2, $3, true, 'invited', $4, $5)",
            )
            .bind(id)
            .bind(&email)
            .bind(&name)
            .bind(c.org_id)
            .bind(&body.role)
            .execute(&mut *tx)
            .await?;
            id
        }
    };
    let token = new_onboard_link(&mut tx, user_id, &c.email).await?;
    events::record(&mut tx, user_id, "team_invited", &body.role, &c.email).await?;
    tx.commit().await?;

    let (emailed, link) = email_invite(&s, &headers, &c, &email, &name, &token).await?;
    Ok((
        StatusCode::CREATED,
        Json(Invited {
            member: member(&s.db, c.org_id, user_id).await?,
            emailed,
            link,
        }),
    ))
}

async fn email_invite(
    s: &IdentityState,
    headers: &HeaderMap,
    c: &Caller,
    email: &str,
    name: &str,
    token: &str,
) -> Result<(bool, Option<String>)> {
    let (team, from): (String, String) = sqlx::query_as(
        "SELECT o.name, u.name FROM identity.orgs o, identity.users u
          WHERE o.id = $1 AND u.id = $2",
    )
    .bind(c.org_id)
    .bind(c.user_id)
    .fetch_one(&s.db)
    .await?;
    let link = format!(
        "{}/onboard#token={token}",
        crate::signin::console_origin(s, headers)
    );
    let text = |link: &str| {
        format!(
            "Hi {name},\n\n\
             {from} invited you to {team} on Floor. Pick how you'll sign in and you're in:\n\n\
             {link}\n\n\
             The link works once, for {ONBOARD_DAYS} days. If it runs out, ask {from} for a new one.\n"
        )
    };
    let emailed = match send(
        s,
        email,
        &format!("{from} invited you to {team} on Floor"),
        &text(&link),
        &text("(the link isn't kept)"),
    )
    .await
    {
        Ok(()) => true,
        Err(e) => {
            tracing::warn!(error = %e, "couldn't email a team invite");
            false
        }
    };
    Ok((emailed, (!emailed).then_some(link)))
}

#[derive(Deserialize)]
struct SetRole {
    role: String,
}

/// Owners left in the team if `id` stopped being one.
/// The team's owners besides this person. Locks the team for the rest of the transaction: two
/// owners removing each other at once must not leave it with none.
async fn owners_without(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    org_id: Uuid,
    id: Uuid,
) -> Result<i64> {
    sqlx::query("SELECT 1 FROM identity.orgs WHERE id = $1 FOR NO KEY UPDATE")
        .bind(org_id)
        .execute(&mut **tx)
        .await?;
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM identity.users
          WHERE org_id = $1 AND customer AND team_role = 'owner' AND status = 'active' AND id <> $2",
    )
    .bind(org_id)
    .bind(id)
    .fetch_one(&mut **tx)
    .await?)
}

async fn set_role(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<Uuid>,
    Json(body): Json<SetRole>,
) -> Result<Json<Member>> {
    let c = caller(&s, &p).await?;
    owner(&c)?;
    role_ok(&body.role)?;
    let m = member(&s.db, c.org_id, id).await?;
    let mut tx = s.db.begin().await?;
    if m.role == "owner"
        && body.role != "owner"
        && owners_without(&mut tx, c.org_id, id).await? == 0
    {
        return Err(Error::conflict(
            "a team needs an owner: make someone else an owner first",
        ));
    }
    sqlx::query("UPDATE identity.users SET team_role = $2, updated_at = now() WHERE id = $1")
        .bind(id)
        .bind(&body.role)
        .execute(&mut *tx)
        .await?;
    events::record(&mut tx, id, "team_role_changed", &body.role, &c.email).await?;
    tx.commit().await?;
    Ok(Json(member(&s.db, c.org_id, id).await?))
}

async fn remove(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode> {
    let c = caller(&s, &p).await?;
    owner(&c)?;
    let m = member(&s.db, c.org_id, id).await?;
    let mut tx = s.db.begin().await?;
    if m.role == "owner" && owners_without(&mut tx, c.org_id, id).await? == 0 {
        return Err(Error::conflict(
            "a team needs an owner: make someone else an owner first",
        ));
    }
    // Kept (disabled) rather than deleted, so their history stays and inviting them again works.
    sqlx::query("UPDATE identity.users SET status = 'disabled', updated_at = now() WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "UPDATE identity.links SET expires_at = now()
          WHERE user_id = $1 AND used_at IS NULL AND expires_at > now()",
    )
    .bind(id)
    .execute(&mut *tx)
    .await?;
    sessions::revoke_all(&mut tx, id).await?;
    crate::access_tokens::revoke_all(&mut tx, id).await?;
    events::record(&mut tx, id, "team_removed", "", &c.email).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn resend(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Result<Json<Invited>> {
    let c = caller(&s, &p).await?;
    owner(&c)?;
    let m = member(&s.db, c.org_id, id).await?;
    if m.status != "invited" {
        return Err(Error::conflict(
            "they've used their link already; they sign in from the console",
        ));
    }
    let mut tx = s.db.begin().await?;
    let token = new_onboard_link(&mut tx, id, &c.email).await?;
    events::record(&mut tx, id, "onboard_link_sent", "", &c.email).await?;
    tx.commit().await?;
    let (emailed, link) = email_invite(&s, &headers, &c, &m.email, &m.name, &token).await?;
    Ok(Json(Invited {
        member: m,
        emailed,
        link,
    }))
}
