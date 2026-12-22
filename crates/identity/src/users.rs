use floor::api::{CreateUser, OrgRef, ProjectRole, UpdateUser, User, UserStatus};
use floor_core::{Error, Result, projects};
use sqlx::types::Json;
use sqlx::{PgConnection, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{events, orgs, password, sessions, validate};

#[derive(sqlx::FromRow)]
struct UserRow {
    id: Uuid,
    email: String,
    name: String,
    org_slug: Option<String>,
    org_name: Option<String>,
    operator: bool,
    customer: bool,
    team_role: Option<String>,
    passkeys: i64,
    github: Option<String>,
    status: String,
    has_password: bool,
    roles: Json<Vec<ProjectRole>>,
    created_at: OffsetDateTime,
    last_sign_in_at: Option<OffsetDateTime>,
    invite_expires_at: Option<OffsetDateTime>,
}

pub(crate) fn parse_status(s: &str) -> UserStatus {
    match s {
        "invited" => UserStatus::Invited,
        "disabled" => UserStatus::Disabled,
        _ => UserStatus::Active,
    }
}

impl From<UserRow> for User {
    fn from(r: UserRow) -> Self {
        Self {
            id: r.id,
            email: r.email,
            name: r.name,
            org: match (r.org_slug, r.org_name) {
                (Some(slug), Some(name)) => Some(OrgRef { slug, name }),
                _ => None,
            },
            operator: r.operator,
            customer: r.customer,
            team_role: r.team_role,
            passkeys: r.passkeys,
            github: r.github,
            status: parse_status(&r.status),
            roles: r.roles.0,
            has_password: r.has_password,
            created_at: r.created_at,
            last_sign_in_at: r.last_sign_in_at,
            invite_expires_at: r.invite_expires_at,
        }
    }
}

macro_rules! select_users {
    ($tail:literal) => {
        concat!(
            "SELECT u.id, u.email, u.name, u.operator, u.customer, u.team_role, u.status, u.created_at,
                    (SELECT count(*) FROM identity.passkeys k WHERE k.user_id = u.id) AS passkeys,
                    (SELECT x.login FROM identity.external_accounts x
                      WHERE x.user_id = u.id AND x.provider = 'github' LIMIT 1) AS github,
                    u.last_sign_in_at, u.password_hash IS NOT NULL AS has_password,
                    o.slug AS org_slug, o.name AS org_name,
                    COALESCE(json_agg(json_build_object('project', p.slug, 'role', r.role)
                                      ORDER BY p.slug) FILTER (WHERE r.user_id IS NOT NULL),
                             '[]') AS roles,
                    (SELECT max(l.expires_at) FROM identity.links l
                     WHERE l.user_id = u.id AND l.kind = 'invite' AND l.used_at IS NULL)
                        AS invite_expires_at
             FROM identity.users u
             LEFT JOIN identity.orgs o ON o.id = u.org_id
             LEFT JOIN identity.user_roles r ON r.user_id = u.id
             LEFT JOIN core.projects p ON p.id = r.project_id ",
            $tail
        )
    };
}

pub async fn list(db: &PgPool) -> Result<Vec<User>> {
    let rows: Vec<UserRow> = sqlx::query_as(select_users!(
        "GROUP BY u.id, o.slug, o.name ORDER BY u.name, u.email"
    ))
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(Into::into).collect())
}

pub async fn get(db: &PgPool, id: Uuid) -> Result<User> {
    let row: Option<UserRow> = sqlx::query_as(select_users!(
        "WHERE u.id = $1 GROUP BY u.id, o.slug, o.name"
    ))
    .bind(id)
    .fetch_optional(db)
    .await?;
    row.map(Into::into)
        .ok_or_else(|| Error::not_found("user not found"))
}

/// What sign-in needs to know about an account.
pub(crate) struct Credentials {
    pub id: Uuid,
    pub password_hash: Option<String>,
    pub status: UserStatus,
    /// A customer (early access): may use the console for their own team.
    pub customer: bool,
}

impl Credentials {
    /// A customer: the people the console is for (super users sign in to the admin panel).
    pub fn console(&self) -> bool {
        self.customer
    }
}

pub(crate) async fn credentials(db: &PgPool, email: &str) -> Result<Option<Credentials>> {
    let row: Option<(Uuid, Option<String>, String, bool)> = sqlx::query_as(
        "SELECT id, password_hash, status, customer FROM identity.users WHERE email = $1",
    )
    .bind(email)
    .fetch_optional(db)
    .await?;
    Ok(
        row.map(|(id, password_hash, status, customer)| Credentials {
            id,
            password_hash,
            status: parse_status(&status),
            customer,
        }),
    )
}

/// Insert a user row inside a transaction; shared by `create` and invites.
pub(crate) async fn insert(
    conn: &mut PgConnection,
    db: &PgPool,
    input: &CreateUser,
    status: UserStatus,
    password_hash: Option<String>,
) -> Result<Uuid> {
    let email = validate::normalize_email(&input.email);
    validate::email(&email)?;
    validate::person_name(&input.name)?;
    let org_id = match &input.org {
        Some(slug) => Some(orgs::id_for_slug(db, slug).await?),
        None => None,
    };
    let team_role = input.team_role.as_deref();
    if let Some(role) = team_role {
        team_role_ok(role)?;
        if org_id.is_none() {
            return Err(Error::invalid(NO_TEAM));
        }
    }
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO identity.users
                (id, email, name, org_id, customer, team_role, status, password_hash)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(id)
    .bind(&email)
    .bind(input.name.trim())
    .bind(org_id)
    .bind(team_role.is_some())
    .bind(team_role)
    .bind(match status {
        UserStatus::Invited => "invited",
        UserStatus::Active => "active",
        UserStatus::Disabled => "disabled",
    })
    .bind(password_hash)
    .execute(&mut *conn)
    .await
    .map_err(
        |e| match e.as_database_error().and_then(|d| d.constraint()) {
            Some("users_email_key") => Error::conflict("a user with this email already exists"),
            _ => e.into(),
        },
    )?;
    Ok(id)
}

/// Super users are accounts of their own (`identity.superusers`): the old flag grants nothing.
const NOT_OPERATORS: &str =
    "super users are accounts of their own now: add one in the admin panel under Super users";

pub(crate) fn no_operators(asked: bool) -> Result<()> {
    if asked {
        return Err(Error::invalid(NOT_OPERATORS));
    }
    Ok(())
}

const NO_TEAM: &str = "pick their team first: the console shows a team's projects";

fn team_role_ok(role: &str) -> Result<()> {
    match role {
        "owner" | "developer" => Ok(()),
        _ => Err(Error::invalid("team_role is owner or developer")),
    }
}

pub async fn create(db: &PgPool, input: CreateUser, actor: &str) -> Result<User> {
    no_operators(input.operator)?;
    let password_hash = match &input.password {
        Some(p) => {
            validate::password(p)?;
            Some(password::hash_blocking(p.clone()).await?)
        }
        None => None,
    };
    let mut tx = db.begin().await?;
    let id = insert(&mut tx, db, &input, UserStatus::Active, password_hash).await?;
    replace_roles(&mut tx, db, id, &input.roles, actor).await?;
    events::record(&mut tx, id, "created", &describe_access(&input), actor).await?;
    tx.commit().await?;
    tracing::info!(user = %id, "user created");
    get(db, id).await
}

pub(crate) fn describe_access(input: &CreateUser) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let (Some(org), Some(role)) = (&input.org, &input.team_role) {
        parts.push(format!("{role} of team {org}"));
    }
    parts.extend(
        input
            .roles
            .iter()
            .map(|r| format!("{} {}", r.project, r.role)),
    );
    if parts.is_empty() {
        "no project access".into()
    } else {
        parts.join(", ")
    }
}

pub async fn update(db: &PgPool, id: Uuid, input: UpdateUser, actor: &str) -> Result<User> {
    no_operators(input.operator == Some(true))?;
    if let Some(Some(role)) = &input.team_role {
        team_role_ok(role)?;
    }
    if let Some(name) = &input.name {
        validate::person_name(name)?;
    }
    let status = match input.status {
        None => None,
        Some(UserStatus::Active) => Some("active"),
        Some(UserStatus::Disabled) => Some("disabled"),
        Some(UserStatus::Invited) => {
            return Err(Error::invalid(
                "status can only be set to active or disabled",
            ));
        }
    };
    let org_id = match &input.org {
        Some(Some(slug)) => Some(Some(orgs::id_for_slug(db, slug).await?)),
        Some(None) => Some(None),
        None => None,
    };

    let mut tx = db.begin().await?;
    type Before = (String, bool, Option<Uuid>, bool, Option<String>);
    let before: Option<Before> = sqlx::query_as(
        "SELECT status, operator, org_id, customer, team_role FROM identity.users
          WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((old_status, old_operator, old_org, old_customer, old_role)) = before else {
        return Err(Error::not_found("user not found"));
    };
    if matches!(input.team_role, Some(Some(_))) && org_id.unwrap_or(old_org).is_none() {
        return Err(Error::invalid(NO_TEAM));
    }
    if old_status == "invited" && status == Some("active") {
        return Err(Error::invalid(
            "an invited user becomes active by using their invite link",
        ));
    }

    sqlx::query(
        "UPDATE identity.users SET
            name = COALESCE($2, name),
            org_id = CASE WHEN $3 THEN $4 ELSE org_id END,
            operator = COALESCE($5, operator),
            status = COALESCE($6, status),
            customer = CASE WHEN $7 THEN $8::text IS NOT NULL ELSE customer END,
            team_role = CASE WHEN $7 THEN $8 ELSE team_role END,
            updated_at = now()
         WHERE id = $1",
    )
    .bind(id)
    .bind(input.name.as_deref().map(str::trim))
    .bind(org_id.is_some())
    .bind(org_id.flatten())
    .bind(input.operator)
    .bind(status)
    .bind(input.team_role.is_some())
    .bind(input.team_role.clone().flatten())
    .execute(&mut *tx)
    .await?;

    if let Some(role) = &input.team_role
        && (*role != old_role || role.is_some() != old_customer)
    {
        let detail = role.as_deref().unwrap_or("none");
        events::record(&mut tx, id, "team_role_changed", detail, actor).await?;
        if role.is_none() {
            // The console is theirs no more: their sessions there end.
            sessions::revoke_all(&mut tx, id).await?;
        }
    }
    if let Some(s) = status
        && s != old_status
    {
        events::record(&mut tx, id, s, "", actor).await?;
        if s == "disabled" {
            sessions::revoke_all(&mut tx, id).await?;
        }
    }
    if let Some(op) = input.operator
        && op != old_operator
    {
        let detail = if op { "granted" } else { "removed" };
        events::record(&mut tx, id, "operator_changed", detail, actor).await?;
    }
    tx.commit().await?;
    get(db, id).await
}

/// Set a password directly (operator action). Signs the user out everywhere.
pub async fn set_password(db: &PgPool, id: Uuid, new_password: &str, actor: &str) -> Result<()> {
    validate::password(new_password)?;
    let hash = password::hash_blocking(new_password.to_owned()).await?;
    let mut tx = db.begin().await?;
    let done = sqlx::query(
        "UPDATE identity.users SET password_hash = $2, updated_at = now(),
                status = CASE WHEN status = 'invited' THEN 'active' ELSE status END
         WHERE id = $1",
    )
    .bind(id)
    .bind(hash)
    .execute(&mut *tx)
    .await?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found("user not found"));
    }
    sessions::revoke_all(&mut tx, id).await?;
    events::record(&mut tx, id, "password_set", "set by an operator", actor).await?;
    tx.commit().await?;
    Ok(())
}

pub async fn set_roles(
    db: &PgPool,
    id: Uuid,
    roles: Vec<ProjectRole>,
    actor: &str,
) -> Result<User> {
    let mut tx = db.begin().await?;
    let exists: Option<Uuid> =
        sqlx::query_scalar("SELECT id FROM identity.users WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
    if exists.is_none() {
        return Err(Error::not_found("user not found"));
    }
    replace_roles(&mut tx, db, id, &roles, actor).await?;
    let detail = if roles.is_empty() {
        "no project access".to_owned()
    } else {
        roles
            .iter()
            .map(|r| format!("{} {}", r.project, r.role))
            .collect::<Vec<_>>()
            .join(", ")
    };
    events::record(&mut tx, id, "roles_changed", &detail, actor).await?;
    tx.commit().await?;
    get(db, id).await
}

pub(crate) async fn replace_roles(
    conn: &mut PgConnection,
    db: &PgPool,
    user_id: Uuid,
    roles: &[ProjectRole],
    actor: &str,
) -> Result<()> {
    let mut seen = std::collections::HashSet::new();
    for r in roles {
        if !seen.insert(r.project.as_str()) {
            return Err(Error::invalid(format!(
                "a user can hold one role per project; {:?} is listed twice",
                r.project
            )));
        }
    }
    sqlx::query("DELETE FROM identity.user_roles WHERE user_id = $1")
        .bind(user_id)
        .execute(&mut *conn)
        .await?;
    for r in roles {
        let project_id = projects::id_for_slug(db, &r.project).await?;
        sqlx::query(
            "INSERT INTO identity.user_roles (user_id, project_id, role, granted_by)
             VALUES ($1, $2, $3, $4)",
        )
        .bind(user_id)
        .bind(project_id)
        .bind(&r.role)
        .bind(actor)
        .execute(&mut *conn)
        .await
        .map_err(
            |e| match e.as_database_error().and_then(|d| d.constraint()) {
                Some("user_roles_role_fkey") => Error::invalid(format!(
                    "project {:?} has no role {:?}; add it to the project's roles first",
                    r.project, r.role
                )),
                _ => e.into(),
            },
        )?;
    }
    Ok(())
}

pub async fn delete(db: &PgPool, id: Uuid) -> Result<()> {
    let done = sqlx::query("DELETE FROM identity.users WHERE id = $1")
        .bind(id)
        .execute(db)
        .await?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found("user not found"));
    }
    tracing::info!(user = %id, "user deleted");
    Ok(())
}
