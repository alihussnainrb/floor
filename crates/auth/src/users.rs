//! A project's users: who they are, how they're found, and what an admin can change.

use floor::api::{AuthStats, AuthUser, AuthUserOrg, AuthUserStatus, AuthUsers};
use floor_core::{Error, Result};
use serde_json::Value;
use sqlx::PgPool;
use sqlx::types::Json;
use time::OffsetDateTime;
use uuid::Uuid;

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Row {
    pub id: Uuid,
    pub project_id: Uuid,
    pub email: Option<String>,
    pub username: Option<String>,
    pub phone: Option<String>,
    pub name: String,
    pub org: Option<String>,
    pub role: Option<String>,
    pub status: String,
    pub password_hash: Option<String>,
    pub email_confirmed_at: Option<OffsetDateTime>,
    pub phone_confirmed_at: Option<OffsetDateTime>,
    pub created_by: String,
    pub failed_attempts: i32,
    pub locked_until: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
    pub last_sign_in_at: Option<OffsetDateTime>,
    pub last_method: Option<String>,
    pub public_metadata: Json<Value>,
    pub private_metadata: Json<Value>,
    pub unsafe_metadata: Json<Value>,
    pub last_org_id: Option<Uuid>,
}

pub(crate) const COLUMNS: &str = "id, project_id, email, username, phone, name, org, role, status,
    password_hash, email_confirmed_at, phone_confirmed_at, created_by, failed_attempts,
    locked_until, created_at, last_sign_in_at, last_method, public_metadata, private_metadata,
    unsafe_metadata, last_org_id";

/// Whether an account holds its phone number. One typed beside an email at sign-up is only a claim
/// until a code proves it (the unique index on phone numbers says the same).
const HOLDS_PHONE: &str =
    "(phone_confirmed_at IS NOT NULL OR email IS NULL OR created_by <> 'sign-up')";

impl Row {
    /// Someone signed up with this email, and nobody has shown that it's theirs.
    pub fn claims_email(&self) -> bool {
        self.email.is_some()
            && self.email_confirmed_at.is_none()
            && self.created_by == "sign-up"
            && self.status == "active"
    }

    /// `phone` is this account's, but only by its own word ([`HOLDS_PHONE`]).
    pub fn claims_phone(&self, phone: &str) -> bool {
        self.phone.as_deref() == Some(phone)
            && self.phone_confirmed_at.is_none()
            && self.email.is_some()
            && self.created_by == "sign-up"
    }

    /// What the backend and the console see: with the private metadata.
    pub fn full(&self) -> AuthUser {
        AuthUser {
            private_metadata: Some(self.private_metadata.0.clone()),
            ..self.user()
        }
    }

    /// What the app (the person themselves) sees.
    pub fn user(&self) -> AuthUser {
        AuthUser {
            id: self.id,
            email: self.email.clone(),
            username: self.username.clone(),
            phone: self.phone.clone(),
            name: self.name.clone(),
            org: self.org.clone(),
            role: self.role.clone(),
            status: status(&self.status),
            email_confirmed: self.email_confirmed_at.is_some(),
            phone_confirmed: self.phone_confirmed_at.is_some(),
            has_password: self.password_hash.is_some(),
            created_at: self.created_at,
            last_sign_in_at: self.last_sign_in_at,
            last_method: self.last_method.clone(),
            public_metadata: self.public_metadata.0.clone(),
            unsafe_metadata: self.unsafe_metadata.0.clone(),
            private_metadata: None,
            orgs: Vec::new(),
        }
    }
}

fn status(s: &str) -> AuthUserStatus {
    match s {
        "invited" => AuthUserStatus::Invited,
        "disabled" => AuthUserStatus::Disabled,
        _ => AuthUserStatus::Active,
    }
}

/// `Ayesha@Example.COM ` → `ayesha@example.com`.
pub fn email(e: &str) -> Result<String> {
    let e = e.trim().to_lowercase();
    let ok = e.len() <= 254
        && e.split_once('@').is_some_and(|(local, domain)| {
            !local.is_empty()
                && domain.contains('.')
                && !domain.starts_with('.')
                && !domain.ends_with('.')
        })
        && !e.chars().any(char::is_whitespace);
    if ok {
        Ok(e)
    } else {
        Err(Error::invalid(format!("{e:?} isn't an email address")))
    }
}

/// `Gate2-Morning` → `gate2-morning`: 2 to 63 of a-z, 0-9, `.`, `_`, `-`.
pub fn username(u: &str) -> Result<String> {
    let u = u.trim().to_lowercase();
    let ok = (2..=63).contains(&u.len())
        && u.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
        && u.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'));
    if ok {
        Ok(u)
    } else {
        Err(Error::invalid(
            "a username is 2 to 63 letters, digits, dots, dashes or underscores",
        ))
    }
}

/// `+92 300 123-4567` → `+923001234567` (E.164).
pub fn phone(p: &str) -> Result<String> {
    let p: String = p
        .chars()
        .filter(|c| !matches!(c, ' ' | '-' | '(' | ')'))
        .collect();
    let ok = p.starts_with('+')
        && (8..=16).contains(&p.len())
        && p[1..].chars().all(|c| c.is_ascii_digit())
        && !p[1..].starts_with('0');
    if ok {
        Ok(p)
    } else {
        Err(Error::invalid(
            "a phone number is in international form, like +923001234567",
        ))
    }
}

pub fn name(n: &str) -> Result<String> {
    let n = n.trim().to_owned();
    if n.chars().count() > 100 {
        return Err(Error::invalid("a name is at most 100 characters"));
    }
    Ok(n)
}

pub fn org(o: &str) -> Result<String> {
    let o = o.trim().to_lowercase();
    let ok = (1..=63).contains(&o.len())
        && o.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
        && o.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if ok {
        Ok(o)
    } else {
        Err(Error::invalid(
            "an org is a slug: letters, digits and dashes",
        ))
    }
}

/// A role must be one of the project's roles.
pub async fn check_role(db: &PgPool, project: Uuid, role: &str) -> Result<()> {
    let roles: Vec<String> = sqlx::query_scalar(
        "SELECT role FROM identity.project_roles WHERE project_id = $1 ORDER BY role",
    )
    .bind(project)
    .fetch_all(db)
    .await?;
    if roles.iter().any(|r| r == role) {
        Ok(())
    } else if roles.is_empty() {
        Err(Error::invalid(format!(
            "{role:?} isn't a role: the project has none yet (Auth › Roles and permissions)"
        )))
    } else {
        Err(Error::invalid(format!(
            "{role:?} isn't one of the project's roles ({})",
            roles.join(", ")
        )))
    }
}

pub async fn by_id(db: &PgPool, project: Uuid, id: Uuid) -> Result<Row> {
    sqlx::query_as::<_, Row>(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM auth.users WHERE project_id = $1 AND id = $2"
    )))
    .bind(project)
    .bind(id)
    .fetch_optional(db)
    .await?
    .ok_or_else(|| Error::not_found("no such user"))
}

/// The user with this email, username or phone in the project. A phone number an account only
/// claims doesn't find it.
pub async fn find(db: &PgPool, project: Uuid, column: Ident<'_>) -> Result<Option<Row>> {
    let (col, value) = match column {
        Ident::Email(v) => ("email".to_owned(), v),
        Ident::Username(v) => ("username".to_owned(), v),
        Ident::Phone(v) => (format!("{HOLDS_PHONE} AND phone"), v),
    };
    Ok(sqlx::query_as::<_, Row>(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM auth.users WHERE project_id = $1 AND {col} = $2"
    )))
    .bind(project)
    .bind(value)
    .fetch_optional(db)
    .await?)
}

#[derive(Debug, Clone, Copy)]
pub enum Ident<'a> {
    Email(&'a str),
    Username(&'a str),
    Phone(&'a str),
}

pub struct New {
    pub email: Option<String>,
    pub username: Option<String>,
    pub phone: Option<String>,
    pub name: String,
    pub org: Option<String>,
    pub role: Option<String>,
    pub status: &'static str,
    pub password_hash: Option<String>,
    pub email_confirmed: bool,
    pub phone_confirmed: bool,
    pub created_by: String,
}

pub async fn insert(db: &PgPool, project: Uuid, n: New) -> Result<Row> {
    if n.email.is_none() && n.username.is_none() && n.phone.is_none() {
        return Err(Error::invalid(
            "a user needs an email, a username or a phone number",
        ));
    }
    if let Some(role) = &n.role {
        check_role(db, project, role).await?;
    }
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO auth.users (id, project_id, email, username, phone, name, org, role, status,
                password_hash, email_confirmed_at, phone_confirmed_at, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10,
                 CASE WHEN $11 THEN now() END, CASE WHEN $12 THEN now() END, $13)",
    )
    .bind(id)
    .bind(project)
    .bind(&n.email)
    .bind(&n.username)
    .bind(&n.phone)
    .bind(&n.name)
    .bind(&n.org)
    .bind(&n.role)
    .bind(n.status)
    .bind(&n.password_hash)
    .bind(n.email_confirmed)
    .bind(n.phone_confirmed)
    .bind(&n.created_by)
    .execute(db)
    .await
    .map_err(taken)?;
    by_id(db, project, id).await
}

/// Someone else has the email, username or phone number.
fn taken(e: sqlx::Error) -> Error {
    match &e {
        sqlx::Error::Database(d) if d.is_unique_violation() => {
            let what = match d.constraint() {
                Some(c) if c.contains("username") => "username",
                Some(c) if c.contains("phone") => "phone number",
                _ => "email",
            };
            Error::conflict(format!("someone in this project already has that {what}"))
        }
        _ => e.into(),
    }
}

/// Which users a list has: all of what's set must match.
#[derive(Debug, Clone, Copy, Default)]
pub struct UserFilter<'a> {
    pub status: Option<&'a str>,
    pub q: Option<&'a str>,
    /// The project role they have.
    pub role: Option<&'a str>,
    /// A role they have in some organization.
    pub org_role: Option<&'a str>,
}

/// A page of users, newest first, filtered by status and a search over name, email, username
/// and phone. `before` is the last page's `next`.
pub async fn list(
    db: &PgPool,
    project: Uuid,
    f: UserFilter<'_>,
    before: Option<&str>,
    limit: i64,
) -> Result<AuthUsers> {
    let UserFilter {
        status,
        q,
        role,
        org_role,
    } = f;
    let before: Option<Uuid> = before.and_then(|b| b.parse().ok());
    let like = q.map(str::trim).filter(|q| !q.is_empty()).map(|q| {
        format!(
            "%{}%",
            q.replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
        )
    });
    let limit = limit.clamp(1, 200);
    const MATCHES: &str = "project_id = $1
            AND ($2::text IS NULL OR status = $2)
            AND ($3::text IS NULL OR name ILIKE $3 OR email ILIKE $3 OR username ILIKE $3 OR phone ILIKE $3)
            AND ($4::text IS NULL OR role = $4)
            AND ($5::text IS NULL OR id IN (SELECT m.user_id FROM auth.memberships m
                                             WHERE m.project_id = $1 AND m.role = $5))";
    let total: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT count(*) FROM auth.users WHERE {MATCHES}"
    )))
    .bind(project)
    .bind(status)
    .bind(&like)
    .bind(role)
    .bind(org_role)
    .fetch_one(db)
    .await?;
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM auth.users
          WHERE {MATCHES}
            AND ($6::uuid IS NULL OR id < $6)
          ORDER BY id DESC LIMIT $7"
    )))
    .bind(project)
    .bind(status)
    .bind(&like)
    .bind(role)
    .bind(org_role)
    .bind(before)
    .bind(limit + 1)
    .fetch_all(db)
    .await?;
    let more = rows.len() as i64 > limit;
    let mut users: Vec<AuthUser> = rows.iter().take(limit as usize).map(Row::full).collect();
    let ids: Vec<Uuid> = users.iter().map(|u| u.id).collect();
    let orgs: Vec<(Uuid, Uuid, String, String, String)> = sqlx::query_as(
        "SELECT m.user_id, o.id, o.slug, o.name, m.role
           FROM auth.memberships m JOIN auth.orgs o ON o.id = m.org_id
          WHERE m.user_id = ANY($1) ORDER BY m.created_at",
    )
    .bind(&ids)
    .fetch_all(db)
    .await?;
    for (user, id, slug, name, role) in orgs {
        if let Some(u) = users.iter_mut().find(|u| u.id == user) {
            u.orgs.push(AuthUserOrg {
                id,
                slug,
                name,
                role,
            });
        }
    }
    Ok(AuthUsers {
        total,
        next: more
            .then(|| users.last().map(|u| u.id.to_string()))
            .flatten(),
        users,
    })
}

pub async fn stats(db: &PgPool, project: Uuid) -> Result<AuthStats> {
    let (users, signed_in_week, invited): (i64, i64, i64) = sqlx::query_as(
        "SELECT count(*),
                count(*) FILTER (WHERE last_sign_in_at > now() - interval '7 days'),
                count(*) FILTER (WHERE status = 'invited')
           FROM auth.users WHERE project_id = $1",
    )
    .bind(project)
    .fetch_one(db)
    .await?;
    let failed_today: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM auth.events
          WHERE project_id = $1 AND kind = 'sign_in_failed' AND at > date_trunc('day', now())",
    )
    .bind(project)
    .fetch_one(db)
    .await?;
    Ok(AuthStats {
        users,
        signed_in_week,
        invited,
        failed_today,
    })
}

/// An address someone may have shown to be theirs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Address {
    Email,
    Phone,
}

/// What becomes of a password that was set before the first proof of an address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Password {
    /// The proof came with the password: a sign-up's own confirm link, or a password just chosen.
    Keep,
    /// It may be a stranger's.
    Drop,
}

/// Notes that the person holds `address`: a code or link sent there came back.
///
/// On an account made by signing up, the first proof decides whose it is: the email's, when it has
/// one. What was there before may be a stranger's, who signed up with an address that isn't theirs
/// and waits for its owner. So the password goes (unless `password` says whose it is), the
/// sessions end, and a phone number that was confirmed before the email is only a claim again.
///
/// With the email's proof the account also gets what a backend granted the address. The
/// organization in it is returned, for the caller to put them in ([`crate::orgs::place`]).
pub async fn confirm(
    db: &PgPool,
    project: Uuid,
    user: Uuid,
    address: Address,
    password: Password,
) -> Result<(Row, Option<String>)> {
    let done: Option<(bool, bool, Option<String>)> = sqlx::query_as(
        "WITH old AS (
             SELECT id, password_hash IS NOT NULL AS had_password, granted_role, granted_org,
                    created_by = 'sign-up' AND email_confirmed_at IS NULL
                        AND CASE WHEN phone_confirmed_at IS NULL THEN $4 ELSE $3 END AS strangers
               FROM auth.users WHERE project_id = $1 AND id = $2 FOR UPDATE)
         UPDATE auth.users u
            SET email_confirmed_at = CASE WHEN $3 THEN coalesce(u.email_confirmed_at, now())
                                          ELSE u.email_confirmed_at END,
                phone_confirmed_at = CASE WHEN NOT $3 THEN coalesce(u.phone_confirmed_at, now())
                                          WHEN NOT old.strangers THEN u.phone_confirmed_at END,
                password_hash = CASE WHEN NOT old.strangers THEN u.password_hash END,
                role = CASE WHEN $3 THEN coalesce(old.granted_role, u.role) ELSE u.role END,
                granted_role = CASE WHEN NOT $3 THEN old.granted_role END,
                granted_org = CASE WHEN NOT $3 THEN old.granted_org END
           FROM old WHERE u.id = old.id
         RETURNING old.strangers, old.strangers AND old.had_password,
                   CASE WHEN $3 THEN old.granted_org END",
    )
    .bind(project)
    .bind(user)
    .bind(address == Address::Email)
    .bind(password == Password::Drop)
    .fetch_optional(db)
    .await
    .map_err(taken)?;
    let (strangers, dropped, org) = done.unwrap_or_default();
    if strangers {
        end_sessions(db, user, None).await?;
    }
    if dropped {
        crate::event(
            db,
            project,
            Some(user),
            "password_removed",
            "set before the address was confirmed",
            None,
        )
        .await;
    }
    Ok((by_id(db, project, user).await?, org))
}

/// Keeps what a backend gave to an address its account only claims, until it's proven
/// ([`confirm`]).
pub async fn grant_when_proven(
    db: &PgPool,
    user: Uuid,
    role: &str,
    org: Option<&str>,
) -> Result<()> {
    sqlx::query("UPDATE auth.users SET granted_role = $2, granted_org = $3 WHERE id = $1")
        .bind(user)
        .bind(role)
        .bind(org)
        .execute(db)
        .await?;
    Ok(())
}

/// Ends every session of a user (a password change, a disable).
pub async fn end_sessions(db: &PgPool, user: Uuid, except: Option<Uuid>) -> Result<u64> {
    Ok(sqlx::query(
        "UPDATE auth.sessions SET revoked_at = now()
          WHERE user_id = $1 AND revoked_at IS NULL AND ($2::uuid IS NULL OR id <> $2)",
    )
    .bind(user)
    .bind(except)
    .execute(db)
    .await?
    .rows_affected())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifiers_are_tidied_or_refused() {
        assert_eq!(email(" Ayesha@Example.COM ").unwrap(), "ayesha@example.com");
        assert!(email("not-an-email").is_err());
        assert!(email("a@b").is_err());
        assert_eq!(username("Gate2-Morning").unwrap(), "gate2-morning");
        assert!(username("x").is_err());
        assert!(username("-gate").is_err());
        assert_eq!(phone("+92 300 123-4567").unwrap(), "+923001234567");
        assert!(phone("03001234567").is_err());
        assert!(phone("+0300").is_err());
        assert_eq!(org("Gulberg-Residency").unwrap(), "gulberg-residency");
    }
}
