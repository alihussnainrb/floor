//! A project's Auth settings: the methods it turned on, who may sign up, sessions.

use floor::api::{AuthMethods, AuthOrgSettings, AuthPermissionsFrom, AuthSettings, SignupMode};
use floor_core::{Error, Result};
use sqlx::PgPool;
use uuid::Uuid;

#[derive(sqlx::FromRow)]
struct Row {
    methods: sqlx::types::Json<AuthMethods>,
    signup: String,
    signup_domains: Vec<String>,
    signup_role: Option<String>,
    session_days: i32,
    idle_minutes: Option<i32>,
    access_minutes: i32,
    single_session: bool,
    invite_days: i32,
    orgs: sqlx::types::Json<AuthOrgSettings>,
}

/// The project's settings; a project that never saved any has every method off and invites
/// only.
pub async fn get(db: &PgPool, project: Uuid) -> Result<AuthSettings> {
    let row: Option<Row> = sqlx::query_as(
        "SELECT methods, signup, signup_domains, signup_role, session_days, idle_minutes,
                access_minutes, single_session, invite_days, orgs
           FROM auth.settings WHERE project_id = $1",
    )
    .bind(project)
    .fetch_optional(db)
    .await?;
    Ok(match row {
        None => AuthSettings::default(),
        Some(r) => AuthSettings {
            methods: r.methods.0,
            signup: match r.signup.as_str() {
                "open" => SignupMode::Open,
                "domains" => SignupMode::Domains,
                _ => SignupMode::Invite,
            },
            signup_domains: r.signup_domains,
            signup_role: r.signup_role,
            session_days: r.session_days,
            idle_minutes: r.idle_minutes,
            access_minutes: r.access_minutes,
            single_session: r.single_session,
            invite_days: r.invite_days,
            orgs: r.orgs.0,
        },
    })
}

fn check(s: &AuthSettings) -> Result<()> {
    let m = &s.methods;
    if !(6..=128).contains(&m.email_password.min_length) {
        return Err(Error::invalid(
            "the shortest password is 6 to 128 characters",
        ));
    }
    if s.signup == SignupMode::Domains {
        if s.signup_domains.is_empty() {
            return Err(Error::invalid("name at least one domain for sign-ups"));
        }
        if !m.email_password.on && !m.email_code.on {
            return Err(Error::invalid(
                "sign-ups by email domain need an email method (email and password, or an email code)",
            ));
        }
        if m.email_password.on && !m.email_password.confirm_email {
            return Err(Error::invalid(
                "with sign-ups by email domain, turn on confirming the email: otherwise anyone can sign up with an address there",
            ));
        }
    }
    for d in &s.signup_domains {
        let ok = d.len() <= 253
            && d.contains('.')
            && d.split('.').all(|l| {
                !l.is_empty()
                    && l.len() <= 63
                    && l.chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
            });
        if !ok {
            return Err(Error::invalid(format!(
                "{d:?} isn't a domain like example.com"
            )));
        }
    }
    if !(1..=365).contains(&s.session_days) {
        return Err(Error::invalid("sessions last 1 to 365 days"));
    }
    if s.idle_minutes.is_some_and(|m| !(5..=43_200).contains(&m)) {
        return Err(Error::invalid(
            "idle sign-out is 5 minutes to 30 days, or never",
        ));
    }
    if !(5..=1440).contains(&s.access_minutes) {
        return Err(Error::invalid("access tokens last 5 minutes to a day"));
    }
    if !(1..=30).contains(&s.invite_days) {
        return Err(Error::invalid("invites last 1 to 30 days"));
    }
    Ok(())
}

pub async fn put(
    db: &PgPool,
    project: Uuid,
    mut s: AuthSettings,
    actor: &str,
) -> Result<AuthSettings> {
    s.signup_domains = s
        .signup_domains
        .iter()
        .map(|d| d.trim().trim_start_matches('@').to_lowercase())
        .filter(|d| !d.is_empty())
        .collect();
    check(&s)?;
    if s.orgs.permissions_from.is_none() {
        // Left out by a client that doesn't know it.
        s.orgs.permissions_from = get(db, project).await?.orgs.permissions_from;
    }
    // Phone codes go by SMS, through the project's own provider.
    if s.methods.phone_code.on {
        let sms: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM notify.providers
                            WHERE project_id = $1 AND channel = 'sms' AND role <> 'off')",
        )
        .bind(project)
        .fetch_one(db)
        .await?;
        if !sms {
            return Err(Error::invalid(
                "phone codes go by SMS: add an SMS provider first (Messages → Providers)",
            ));
        }
    }
    if let Some(role) = &s.signup_role {
        crate::users::check_role(db, project, role).await?;
    }
    crate::orgs::check_settings(db, project, &s.orgs).await?;
    let signup = match s.signup {
        SignupMode::Invite => "invite",
        SignupMode::Open => "open",
        SignupMode::Domains => "domains",
    };
    sqlx::query(
        "INSERT INTO auth.settings (project_id, methods, signup, signup_domains, signup_role,
                session_days, idle_minutes, access_minutes, single_session, invite_days, updated_by,
                orgs)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)
         ON CONFLICT (project_id) DO UPDATE SET
            methods = EXCLUDED.methods, signup = EXCLUDED.signup,
            signup_domains = EXCLUDED.signup_domains, signup_role = EXCLUDED.signup_role,
            session_days = EXCLUDED.session_days, idle_minutes = EXCLUDED.idle_minutes,
            access_minutes = EXCLUDED.access_minutes, single_session = EXCLUDED.single_session,
            invite_days = EXCLUDED.invite_days, updated_by = EXCLUDED.updated_by,
            orgs = EXCLUDED.orgs, updated_at = now()",
    )
    .bind(project)
    .bind(sqlx::types::Json(&s.methods))
    .bind(signup)
    .bind(&s.signup_domains)
    .bind(&s.signup_role)
    .bind(s.session_days)
    .bind(s.idle_minutes)
    .bind(s.access_minutes)
    .bind(s.single_session)
    .bind(s.invite_days)
    .bind(actor)
    .bind(sqlx::types::Json(&s.orgs))
    .execute(db)
    .await?;
    tracing::info!(%project, %actor, "auth settings saved");
    if s.orgs.permissions_from == Some(AuthPermissionsFrom::Code) {
        // Back from the console, say: the roles get what the code says again.
        crate::code::apply(db, project, &s.orgs, actor, None).await?;
    }
    get(db, project).await
}

/// Whether sign-up may make an account for `email` (or one with no email, by `None`).
pub fn may_sign_up(s: &AuthSettings, email: Option<&str>) -> Result<()> {
    match s.signup {
        SignupMode::Invite => Err(Error::forbidden(
            "accounts are by invite only; ask an admin to invite you",
        )),
        SignupMode::Open => Ok(()),
        SignupMode::Domains => {
            let domain = email.and_then(|e| e.rsplit_once('@')).map(|(_, d)| d);
            if domain.is_some_and(|d| s.signup_domains.iter().any(|x| x == d)) {
                Ok(())
            } else {
                Err(Error::forbidden(
                    "accounts are open only to some email addresses; ask an admin to invite you",
                ))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_refuse_what_cant_work() {
        let mut s = AuthSettings::default();
        assert!(check(&s).is_ok());
        s.methods.phone_code.on = true;
        assert!(check(&s).is_ok(), "phone codes go by SMS");
        s.signup = SignupMode::Domains;
        assert!(check(&s).is_err(), "no domains named");
        s.signup_domains = vec!["gulbergresidency.pk".into()];
        assert!(check(&s).is_err(), "no email method");
        s.methods.email_code.on = true;
        assert!(check(&s).is_ok());
        s.methods.email_password.on = true;
        s.methods.email_password.confirm_email = false;
        assert!(check(&s).is_err(), "anyone could claim an address there");
        s.methods.email_password.confirm_email = true;
        assert!(check(&s).is_ok());
    }

    #[test]
    fn sign_ups_follow_the_mode() {
        let mut s = AuthSettings::default();
        assert!(may_sign_up(&s, Some("a@b.pk")).is_err());
        s.signup = SignupMode::Open;
        assert!(may_sign_up(&s, None).is_ok());
        s.signup = SignupMode::Domains;
        s.signup_domains = vec!["b.pk".into()];
        assert!(may_sign_up(&s, Some("a@b.pk")).is_ok());
        assert!(may_sign_up(&s, Some("a@c.pk")).is_err());
        assert!(may_sign_up(&s, None).is_err());
    }
}
