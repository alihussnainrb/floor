//! One-time links that let someone set their password: invites (7 days) and password resets
//! (24 hours). Until `notify` can email them (Phase 4), operators copy the link from the
//! console or CLI and send it themselves.

use floor::api::{
    CreateInvite, CreateUser, Invited, Link, LinkInfo, LinkKind, UseLink, User, UserStatus,
};
use floor_core::{Error, Result};
use sqlx::{PgConnection, PgPool};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::users::parse_status;
use crate::{events, password, sessions, tokens, users, validate};

fn lifetime(kind: LinkKind) -> Duration {
    match kind {
        LinkKind::Invite => Duration::days(7),
        LinkKind::Reset => Duration::hours(24),
    }
}

fn kind_str(kind: LinkKind) -> &'static str {
    match kind {
        LinkKind::Invite => "invite",
        LinkKind::Reset => "reset",
    }
}

/// Issue a new link, voiding any earlier unused link of the same kind for this user.
pub(crate) async fn issue(
    conn: &mut PgConnection,
    user_id: Uuid,
    kind: LinkKind,
    actor: &str,
) -> Result<Link> {
    sqlx::query(
        "UPDATE identity.links SET expires_at = now()
         WHERE user_id = $1 AND kind = $2 AND used_at IS NULL AND expires_at > now()",
    )
    .bind(user_id)
    .bind(kind_str(kind))
    .execute(&mut *conn)
    .await?;
    let token = tokens::generate(tokens::LINK_PREFIX)?;
    let expires_at = OffsetDateTime::now_utc() + lifetime(kind);
    sqlx::query(
        "INSERT INTO identity.links (id, user_id, kind, token_hash, created_by, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(Uuid::now_v7())
    .bind(user_id)
    .bind(kind_str(kind))
    .bind(tokens::hash(&token))
    .bind(actor)
    .bind(expires_at)
    .execute(&mut *conn)
    .await?;
    Ok(Link {
        kind,
        // In the fragment, which browsers never send: the token stays out of every log.
        path: format!("/welcome#{token}"),
        expires_at,
    })
}

/// Create an invited user (no password yet) with their org and roles, plus an invite link.
pub async fn invite(db: &PgPool, input: CreateInvite, actor: &str) -> Result<Invited> {
    users::no_operators(input.operator)?;
    let as_user = CreateUser {
        email: input.email,
        name: input.name,
        org: input.org,
        operator: false,
        team_role: input.team_role,
        password: None,
        roles: input.roles,
    };
    let mut tx = db.begin().await?;
    let id = users::insert(&mut tx, db, &as_user, UserStatus::Invited, None).await?;
    users::replace_roles(&mut tx, db, id, &as_user.roles, actor).await?;
    let link = issue(&mut tx, id, LinkKind::Invite, actor).await?;
    events::record(
        &mut tx,
        id,
        "invited",
        &users::describe_access(&as_user),
        actor,
    )
    .await?;
    tx.commit().await?;
    tracing::info!(user = %id, "user invited");
    Ok(Invited {
        user: users::get(db, id).await?,
        link,
    })
}

/// New invite link for an invited user, or a password-reset link for an active one.
pub async fn issue_for_user(db: &PgPool, user_id: Uuid, actor: &str) -> Result<Link> {
    let status: Option<String> =
        sqlx::query_scalar("SELECT status FROM identity.users WHERE id = $1")
            .bind(user_id)
            .fetch_optional(db)
            .await?;
    let kind = match status.as_deref().map(parse_status) {
        None => return Err(Error::not_found("user not found")),
        Some(UserStatus::Disabled) => {
            return Err(Error::invalid("enable the user before sending them a link"));
        }
        Some(UserStatus::Invited) => LinkKind::Invite,
        Some(UserStatus::Active) => LinkKind::Reset,
    };
    let mut tx = db.begin().await?;
    let link = issue(&mut tx, user_id, kind, actor).await?;
    let event = match kind {
        LinkKind::Invite => "invite_resent",
        LinkKind::Reset => "reset_link_created",
    };
    events::record(&mut tx, user_id, event, "", actor).await?;
    tx.commit().await?;
    Ok(link)
}

struct ValidLink {
    id: Uuid,
    user_id: Uuid,
    kind: LinkKind,
    expires_at: OffsetDateTime,
}

async fn find_valid(conn: &mut PgConnection, token: &str, lock: bool) -> Result<ValidLink> {
    let sql = if lock {
        "SELECT l.id, l.user_id, l.kind, l.expires_at FROM identity.links l
         JOIN identity.users u ON u.id = l.user_id
         WHERE l.token_hash = $1 AND l.used_at IS NULL AND l.expires_at > now()
           AND l.kind IN ('invite', 'reset') AND u.status <> 'disabled'
         FOR UPDATE OF l, u"
    } else {
        "SELECT l.id, l.user_id, l.kind, l.expires_at FROM identity.links l
         JOIN identity.users u ON u.id = l.user_id
         WHERE l.token_hash = $1 AND l.used_at IS NULL AND l.expires_at > now()
           AND l.kind IN ('invite', 'reset') AND u.status <> 'disabled'"
    };
    let row: Option<(Uuid, Uuid, String, OffsetDateTime)> = sqlx::query_as(sql)
        .bind(tokens::hash(token))
        .fetch_optional(conn)
        .await?;
    let Some((id, user_id, kind, expires_at)) = row else {
        return Err(Error::not_found(
            "this link is invalid, used or expired; ask an operator for a new one",
        ));
    };
    Ok(ValidLink {
        id,
        user_id,
        kind: if kind == "reset" {
            LinkKind::Reset
        } else {
            LinkKind::Invite
        },
        expires_at,
    })
}

pub async fn info(db: &PgPool, token: &str) -> Result<LinkInfo> {
    let mut conn = db.acquire().await?;
    let link = find_valid(&mut conn, token, false).await?;
    let user = users::get(db, link.user_id).await?;
    Ok(LinkInfo {
        kind: link.kind,
        email: user.email,
        name: user.name,
        org: user.org.map(|o| o.name),
        operator: user.operator,
        customer: user.customer,
        expires_at: link.expires_at,
    })
}

/// Set the password from a link. Activates invited users; a reset also signs out everywhere.
pub async fn redeem(db: &PgPool, token: &str, input: UseLink) -> Result<User> {
    validate::password(&input.password)?;
    if let Some(name) = &input.name {
        validate::person_name(name)?;
    }
    // The link first (and locked, with its user, so a disable can't land in between), then
    // the costly hash: a made-up token costs a lookup, not an Argon2 run.
    let mut tx = db.begin().await?;
    let link = find_valid(&mut tx, token, true).await?;
    let hash = password::hash_blocking(input.password).await?;
    sqlx::query("UPDATE identity.links SET used_at = now() WHERE id = $1")
        .bind(link.id)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "UPDATE identity.users SET password_hash = $2, name = COALESCE($3, name),
                status = 'active', updated_at = now()
         WHERE id = $1",
    )
    .bind(link.user_id)
    .bind(hash)
    .bind(input.name.as_deref().map(str::trim))
    .execute(&mut *tx)
    .await?;
    let (kind, detail) = match link.kind {
        LinkKind::Invite => ("invite_accepted", "password set from invite link"),
        LinkKind::Reset => {
            sessions::revoke_all(&mut tx, link.user_id).await?;
            ("password_set", "password reset from link")
        }
    };
    events::record(&mut tx, link.user_id, kind, detail, "the user").await?;
    tx.commit().await?;
    users::get(db, link.user_id).await
}
