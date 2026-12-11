//! What a project's backend may do with its own users (`cx.grant`, `cx.person`,
//! `cx.disable_person`): always that project's users, never anyone else's or an operator.

use floor::api::{AuthUser, AuthUserStatus, CreateAuthUser, UpdateAuthUser};
use floor_core::{Error, Result};

use crate::users::{self, Ident};
use crate::{AuthState, Project};

/// One of the project's users by email; `None` when the project has no such user.
pub async fn person(s: &AuthState, slug: &str, email: &str) -> Result<Option<AuthUser>> {
    let p = crate::project(&s.db, slug).await?;
    let email = users::email(email)?;
    Ok(users::find(&s.db, p.id, Ident::Email(&email))
        .await?
        .map(|u| u.full()))
}

/// What a grant asks for: `role` `None` takes the person's role in the project away.
pub struct Grant {
    pub email: String,
    pub name: Option<String>,
    pub org: Option<String>,
    pub role: Option<String>,
}

/// What a grant did. `user` is `None` when it took a role from someone the project doesn't have.
pub struct Granted {
    pub user: Option<AuthUser>,
    /// The invite link, when the grant made the account. Floor doesn't send it: the backend does.
    pub invite_url: Option<String>,
}

/// Gives one of the project's users `role` (or none, which also ends their sessions); makes the
/// account and an invite link when the project doesn't have them yet.
pub async fn grant(s: &AuthState, slug: &str, g: Grant, actor: &str) -> Result<Granted> {
    let p = crate::project(&s.db, slug).await?;
    let email = users::email(&g.email)?;
    if let Some(role) = &g.role {
        users::check_role(&s.db, p.id, role).await?;
    }
    let settings = crate::settings::get(&s.db, p.id).await?;
    let org = g.org.clone();
    let done: Result<Granted> = match users::find(&s.db, p.id, Ident::Email(&email)).await? {
        Some(u) => {
            let user = crate::admin::update(
                s,
                &p,
                u.id,
                UpdateAuthUser {
                    role: Some(g.role),
                    ..UpdateAuthUser::default()
                },
                actor,
            )
            .await?;
            Ok(Granted {
                user: Some(user),
                invite_url: None,
            })
        }
        None if g.role.is_none() => Ok(Granted {
            user: None,
            invite_url: None,
        }),
        None => {
            let made = crate::flows::create(
                s,
                &p,
                CreateAuthUser {
                    email: Some(email),
                    name: g.name.unwrap_or_default(),
                    org: g.org,
                    role: g.role,
                    send_invite: false,
                    ..CreateAuthUser::default()
                },
                actor,
            )
            .await?;
            Ok(Granted {
                user: Some(made.user),
                invite_url: made.invite_url,
            })
        }
    };
    let done = done?;
    // With organizations on, the grant's org is a membership (the organization is made if new).
    if let (Some(org), Some(user)) = (org, &done.user) {
        crate::orgs::place(&s.db, p.id, &settings.orgs, &org, user.id, "backend").await?;
    }
    Ok(done)
}

/// Disables one of the project's users (their sessions end) or lets them sign in again.
pub async fn set_status(
    s: &AuthState,
    slug: &str,
    email: &str,
    active: bool,
    actor: &str,
) -> Result<AuthUser> {
    let p: Project = crate::project(&s.db, slug).await?;
    let email = users::email(email)?;
    let u = users::find(&s.db, p.id, Ident::Email(&email))
        .await?
        .ok_or_else(|| Error::NotFound(format!("{slug} has no user {email}")))?;
    crate::admin::update(
        s,
        &p,
        u.id,
        UpdateAuthUser {
            status: Some(if active {
                AuthUserStatus::Active
            } else {
                AuthUserStatus::Disabled
            }),
            ..UpdateAuthUser::default()
        },
        actor,
    )
    .await
}
