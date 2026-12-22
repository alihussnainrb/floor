//! How people sign in: each flow checks that the project turned its method on.

use floor::api::{
    AcceptInvite, AuthSession, AuthSettings, Channel, CodeSend, CreateAuthUser, CreatedAuthUser,
    Recover, ResetPassword, SendCode, SignUp, SignedUp, UpdateMe, VerifyCode,
};
use floor_core::{Error, Result};
use floor_identity::{password, tokens};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::send::{Kind, Message};
use crate::sessions::{self, Client};
use crate::users::{self, Address, Ident, New, Password, Row};
use crate::{AuthState, Project};

/// One-time links: `fal_` and 32 random bytes, in the URL's fragment (never sent to a server).
pub const LINK_PREFIX: &str = "fal_";
/// How long a sign-in code or magic link works.
pub const CODE_MINUTES: i64 = 10;
/// Wrong tries a code allows.
pub const CODE_TRIES: i32 = 5;
/// Wrong passwords before an account is locked for [`LOCK_MINUTES`].
pub const MAX_WRONG_PASSWORDS: i32 = 5;
pub const LOCK_MINUTES: i64 = 15;

fn off(method: &str) -> Error {
    Error::forbidden(format!("{method} isn't turned on for this project"))
}

pub(crate) async fn check_password(
    s: &AuthState,
    settings: &AuthSettings,
    pw: &str,
) -> Result<String> {
    let min = settings.methods.email_password.min_length as usize;
    let len = pw.chars().count();
    if len < min {
        return Err(Error::invalid(format!(
            "a password is at least {min} characters"
        )));
    }
    if len > 128 {
        return Err(Error::invalid("a password is at most 128 characters"));
    }
    let _ = s;
    password::hash_blocking(pw.to_owned()).await
}

pub(crate) fn random_code() -> Result<String> {
    let mut b = [0u8; 4];
    getrandom::fill(&mut b).map_err(|e| Error::Internal(anyhow::anyhow!("os rng: {e}")))?;
    Ok(format!("{:06}", u32::from_le_bytes(b) % 1_000_000))
}

/// A code's hash is tied to its project and destination, so one row can't vouch for another.
pub(crate) fn code_hash(project: Uuid, destination: &str, code: &str) -> Vec<u8> {
    Sha256::digest(format!("{project}:{destination}:{code}").as_bytes()).to_vec()
}

/// `redirect_to`, if the project allows it, else its first redirect URL.
pub(crate) async fn redirect(
    s: &AuthState,
    project: &Project,
    wanted: Option<&str>,
) -> Result<String> {
    let allowed: Vec<String> = sqlx::query_scalar(
        "SELECT url FROM auth.redirect_urls WHERE project_id = $1 ORDER BY created_at, url",
    )
    .bind(project.id)
    .fetch_all(&s.db)
    .await?;
    match wanted {
        Some(w) => {
            if allowed.iter().any(|a| redirect_allowed(a, w)) {
                Ok(w.to_owned())
            } else {
                Err(Error::invalid(format!(
                    "{w:?} isn't one of the project's redirect URLs (Auth › Keys and URLs)"
                )))
            }
        }
        // The first exact URL, else the first prefix without its `*`.
        None => allowed
            .iter()
            .find(|a| !a.ends_with('*'))
            .or_else(|| allowed.first())
            .map(|a| a.trim_end_matches('*').to_owned())
            .ok_or_else(|| {
                Error::invalid("the project has no redirect URL for links yet: add one in Auth › Keys and URLs")
            }),
    }
}

/// An exact URL, or a prefix ending in `*`.
pub fn redirect_allowed(allowed: &str, url: &str) -> bool {
    match allowed.strip_suffix('*') {
        Some(prefix) => url.starts_with(prefix),
        None => url == allowed,
    }
}

pub(crate) fn link(base: &str, kind: &str, token: &str) -> String {
    let base = base.split('#').next().unwrap_or(base);
    format!("{base}#type={kind}&token={token}")
}

struct NewChallenge<'a> {
    user: Option<Uuid>,
    purpose: &'a str,
    channel: &'a str,
    destination: &'a str,
    code: Option<&'a str>,
    link_token: Option<&'a str>,
    lasts: Duration,
    by: &'a str,
}

async fn challenge(s: &AuthState, project: &Project, c: NewChallenge<'_>) -> Result<()> {
    sqlx::query(
        "INSERT INTO auth.challenges (id, project_id, user_id, purpose, channel, destination,
                code_hash, link_hash, created_by, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
    )
    .bind(Uuid::now_v7())
    .bind(project.id)
    .bind(c.user)
    .bind(c.purpose)
    .bind(c.channel)
    .bind(c.destination)
    .bind(
        c.code
            .map(|code| code_hash(project.id, c.destination, code)),
    )
    .bind(c.link_token.map(tokens::hash))
    .bind(c.by)
    .bind(OffsetDateTime::now_utc() + c.lasts)
    .execute(&s.db)
    .await?;
    Ok(())
}

/// A link's challenge, still unused: (its id, its user, its destination, its purpose).
async fn find_link(
    s: &AuthState,
    project: &Project,
    token: &str,
    purposes: &[&str],
) -> Result<(Uuid, Option<Uuid>, String, String)> {
    let invalid = || Error::invalid("this link has expired or was used already; ask for a new one");
    if !token.starts_with(LINK_PREFIX) {
        return Err(invalid());
    }
    let row: Option<(Uuid, Option<Uuid>, String, String)> = sqlx::query_as(
        "SELECT id, user_id, destination, purpose FROM auth.challenges
          WHERE project_id = $1 AND link_hash = $2 AND used_at IS NULL AND expires_at > now()
            AND purpose = ANY($3)",
    )
    .bind(project.id)
    .bind(tokens::hash(token))
    .bind(purposes)
    .fetch_optional(&s.db)
    .await?;
    row.ok_or_else(invalid)
}

/// Uses a link up, once everything it's for checked out; a second use loses the race.
async fn use_link(s: &AuthState, id: Uuid) -> Result<()> {
    let done =
        sqlx::query("UPDATE auth.challenges SET used_at = now() WHERE id = $1 AND used_at IS NULL")
            .bind(id)
            .execute(&s.db)
            .await?;
    if done.rows_affected() == 0 {
        return Err(Error::invalid(
            "this link has expired or was used already; ask for a new one",
        ));
    }
    Ok(())
}

/// A link's challenge, used up: (its user, its destination, its purpose).
async fn take_link(
    s: &AuthState,
    project: &Project,
    token: &str,
    purposes: &[&str],
) -> Result<(Option<Uuid>, String, String)> {
    let (id, user, destination, purpose) = find_link(s, project, token, purposes).await?;
    use_link(s, id).await?;
    Ok((user, destination, purpose))
}

// --- sign-up ------------------------------------------------------------------------------------

pub async fn sign_up(
    s: &AuthState,
    project: &Project,
    r: SignUp,
    client: &Client,
) -> Result<SignedUp> {
    let settings = crate::settings::get(&s.db, project.id).await?;
    let m = &settings.methods;
    let email = r.email.as_deref().map(users::email).transpose()?;
    let username = r.username.as_deref().map(users::username).transpose()?;
    let phone = r.phone.as_deref().map(users::phone).transpose()?;
    let name = users::name(r.name.as_deref().unwrap_or_default())?;
    crate::settings::may_sign_up(&settings, email.as_deref())?;
    let password = r.password.as_deref().filter(|p| !p.is_empty());

    // Which method this sign-up is for.
    let (method, next) = match (&email, &username, &phone, password) {
        (Some(_), _, _, Some(_)) if m.email_password.on => (
            "email_password",
            m.email_password.confirm_email.then_some("email"),
        ),
        (Some(_), _, _, Some(_)) => return Err(off("email and password")),
        (None, Some(_), _, Some(_)) if m.username_password.on => ("username_password", None),
        (None, Some(_), _, Some(_)) => return Err(off("username and password")),
        (Some(_), _, _, None) if m.email_code.on => ("email_code", Some("code")),
        (Some(_), _, _, None) => return Err(off("the email code")),
        (None, None, Some(_), None) if m.phone_code.on => ("phone_code", Some("code")),
        (None, None, Some(_), None) => return Err(off("the phone code")),
        _ => {
            return Err(Error::invalid(
                "sign up with an email or username and a password, or an email or phone for a code",
            ));
        }
    };
    let password_hash = match password {
        Some(p) => Some(check_password(s, &settings, p).await?),
        None => None,
    };
    // Where the link goes, before anything is made (no account left behind by a refusal).
    let base = match next {
        Some("email") => Some(redirect(s, project, r.redirect_to.as_deref()).await?),
        Some(_) if email.is_some() && m.email_code.send != CodeSend::Code => {
            Some(redirect(s, project, r.redirect_to.as_deref()).await?)
        }
        _ => None,
    };
    let user = users::insert(
        &s.db,
        project.id,
        New {
            email: email.clone(),
            username,
            phone: phone.clone(),
            name,
            org: None,
            role: settings.signup_role.clone(),
            status: "active",
            password_hash,
            email_confirmed: false,
            phone_confirmed: false,
            created_by: "sign-up".into(),
        },
    )
    .await?;
    crate::event(
        &s.db,
        project.id,
        Some(user.id),
        "signed_up",
        method,
        client.ip.as_deref(),
    )
    .await;

    match next {
        None => Ok(SignedUp {
            session: Some(sessions::issue(s, project, &user, method, client).await?),
            user: user.user(),
            next: None,
        }),
        Some("email") => {
            let to = email.as_deref().unwrap_or_default();
            let token = tokens::generate(LINK_PREFIX).map_err(Error::Internal)?;
            challenge(
                s,
                project,
                NewChallenge {
                    user: Some(user.id),
                    purpose: "confirm",
                    channel: "email",
                    destination: to,
                    code: None,
                    link_token: Some(&token),
                    lasts: Duration::days(1),
                    by: "sign-up",
                },
            )
            .await?;
            let url = link(base.as_deref().unwrap_or_default(), "confirm", &token);
            crate::send::send(
                s,
                project,
                Message {
                    kind: Kind::Confirm,
                    channel: Channel::Email,
                    to,
                    name: &user.name,
                    code: None,
                    link: Some(&url),
                    org: None,
                },
            )
            .await?;
            Ok(SignedUp {
                user: user.user(),
                session: None,
                next: Some("email".into()),
            })
        }
        Some(_) => {
            send_code(
                s,
                project,
                None,
                SendCode {
                    email,
                    phone,
                    create_user: false,
                    redirect_to: r.redirect_to,
                },
                client,
            )
            .await?;
            Ok(SignedUp {
                user: user.user(),
                session: None,
                next: Some("code".into()),
            })
        }
    }
}

// --- passwords ----------------------------------------------------------------------------------

pub async fn password_sign_in(
    s: &AuthState,
    project: &Project,
    email: Option<&str>,
    username: Option<&str>,
    pw: &str,
    client: &Client,
) -> Result<AuthSession> {
    let settings = crate::settings::get(&s.db, project.id).await?;
    let (ident, method, wrong) = match (email, username) {
        (Some(e), _) => {
            if !settings.methods.email_password.on {
                return Err(off("email and password"));
            }
            (Ident::Email(e), "email_password", "wrong email or password")
        }
        (None, Some(u)) => {
            if !settings.methods.username_password.on {
                return Err(off("username and password"));
            }
            (
                Ident::Username(u),
                "username_password",
                "wrong username or password",
            )
        }
        (None, None) => return Err(Error::invalid("give an email or a username")),
    };
    let tidy = match ident {
        Ident::Email(e) => users::email(e).ok(),
        Ident::Username(u) => users::username(u).ok(),
        Ident::Phone(_) => None,
    };
    let user = match &tidy {
        Some(t) => {
            users::find(
                &s.db,
                project.id,
                match ident {
                    Ident::Email(_) => Ident::Email(t),
                    _ => Ident::Username(t),
                },
            )
            .await?
        }
        None => None,
    };
    let now = OffsetDateTime::now_utc();
    if let Some(u) = &user
        && u.locked_until.is_some_and(|l| l > now)
    {
        return Err(Error::TooManyRequests(format!(
            "too many wrong passwords; try again in {LOCK_MINUTES} minutes or reset your password"
        )));
    }
    let ok = password::verify_blocking(
        pw.to_owned(),
        user.as_ref().and_then(|u| u.password_hash.clone()),
    )
    .await?;
    let failed = user.as_ref().filter(|_| !ok).map(|u| u.id);
    let Some(user) = user.filter(|_| ok) else {
        if let Some(id) = failed {
            // Once a lock is over the count starts again: one wrong password must not lock the
            // account for another round.
            sqlx::query(
                "UPDATE auth.users u SET failed_attempts = n.tries,
                        locked_until = CASE WHEN n.tries >= $2
                                            THEN now() + make_interval(mins => $3) END
                   FROM (SELECT id, CASE WHEN locked_until <= now() THEN 1
                                         ELSE failed_attempts + 1 END AS tries
                           FROM auth.users WHERE id = $1 FOR UPDATE) n
                  WHERE u.id = n.id",
            )
            .bind(id)
            .bind(MAX_WRONG_PASSWORDS)
            .bind(LOCK_MINUTES as i32)
            .execute(&s.db)
            .await?;
        }
        crate::event(
            &s.db,
            project.id,
            failed,
            "sign_in_failed",
            method,
            client.ip.as_deref(),
        )
        .await;
        return Err(Error::invalid(wrong));
    };
    match user.status.as_str() {
        "disabled" => return Err(Error::forbidden("this account is disabled")),
        "invited" => {
            return Err(Error::forbidden(
                "finish your invite first: use the link you were sent",
            ));
        }
        _ => {}
    }
    if method == "email_password"
        && settings.methods.email_password.confirm_email
        && user.email_confirmed_at.is_none()
    {
        return Err(Error::forbidden(
            "confirm your email first: use the link we sent you",
        ));
    }
    sessions::issue(s, project, &user, method, client).await
}

pub async fn recover(s: &AuthState, project: &Project, r: Recover, client: &Client) -> Result<()> {
    let settings = crate::settings::get(&s.db, project.id).await?;
    if !settings.methods.email_password.on {
        return Err(off("email and password"));
    }
    let email = users::email(&r.email)?;
    s.limits.take(
        &format!("{}:{email}", project.id),
        crate::limits::CODES_PER_HOUR,
        std::time::Duration::from_secs(3600),
        "reset emails",
    )?;
    let base = redirect(s, project, r.redirect_to.as_deref()).await?;
    // Always the same answer, whether or not there's an account.
    let Some(user) = users::find(&s.db, project.id, Ident::Email(&email)).await? else {
        return Ok(());
    };
    if user.status != "active" {
        return Ok(());
    }
    let token = tokens::generate(LINK_PREFIX).map_err(Error::Internal)?;
    challenge(
        s,
        project,
        NewChallenge {
            user: Some(user.id),
            purpose: "reset",
            channel: "email",
            destination: &email,
            code: None,
            link_token: Some(&token),
            lasts: Duration::hours(1),
            by: "recover",
        },
    )
    .await?;
    let url = link(&base, "reset", &token);
    crate::send::send(
        s,
        project,
        Message {
            kind: Kind::Reset,
            channel: Channel::Email,
            to: &email,
            name: &user.name,
            code: None,
            link: Some(&url),
            org: None,
        },
    )
    .await?;
    crate::event(
        &s.db,
        project.id,
        Some(user.id),
        "reset_sent",
        "",
        client.ip.as_deref(),
    )
    .await;
    Ok(())
}

pub async fn reset(
    s: &AuthState,
    project: &Project,
    r: ResetPassword,
    client: &Client,
) -> Result<AuthSession> {
    let settings = crate::settings::get(&s.db, project.id).await?;
    let (link, user, _, _) = find_link(s, project, &r.token, &["reset"]).await?;
    let user = user.ok_or_else(|| Error::invalid("this link has no account"))?;
    let hash = check_password(s, &settings, &r.password).await?;
    use_link(s, link).await?;
    proven(s, project, &settings, user, Address::Email, Password::Drop).await?;
    sqlx::query(
        "UPDATE auth.users SET password_hash = $2, failed_attempts = 0, locked_until = NULL,
                updated_at = now() WHERE id = $1",
    )
    .bind(user)
    .bind(hash)
    .execute(&s.db)
    .await?;
    users::end_sessions(&s.db, user, None).await?;
    crate::event(
        &s.db,
        project.id,
        Some(user),
        "password_reset",
        "",
        client.ip.as_deref(),
    )
    .await;
    let row = users::by_id(&s.db, project.id, user).await?;
    sessions::issue(s, project, &row, "email_password", client).await
}

// --- codes and links ----------------------------------------------------------------------------

/// `me` is who asks, when they're signed in: a code to a phone number of theirs that isn't
/// confirmed yet confirms it.
pub async fn send_code(
    s: &AuthState,
    project: &Project,
    me: Option<&(Row, Uuid)>,
    r: SendCode,
    client: &Client,
) -> Result<()> {
    let settings = crate::settings::get(&s.db, project.id).await?;
    let m = &settings.methods;
    let (ident, destination, channel, kind) = match (&r.email, &r.phone) {
        (Some(e), _) => {
            if !m.email_code.on {
                return Err(off("the email code"));
            }
            let e = users::email(e)?;
            (Ident::Email(""), e, Channel::Email, Kind::EmailCode)
        }
        (None, Some(p)) => {
            if !m.phone_code.on {
                return Err(off("the phone code"));
            }
            let p = users::phone(p)?;
            (Ident::Phone(""), p, Channel::Sms, Kind::PhoneCode)
        }
        (None, None) => return Err(Error::invalid("give an email or a phone number")),
    };
    let ident = match ident {
        Ident::Email(_) => Ident::Email(&destination),
        _ => Ident::Phone(&destination),
    };
    let mine = match ident {
        Ident::Phone(p) => confirming(me, p)?,
        _ => None,
    };
    s.limits.take(
        &format!("{}:{destination}", project.id),
        crate::limits::CODES_PER_HOUR,
        std::time::Duration::from_secs(3600),
        "codes",
    )?;
    let user = match mine {
        Some(me) => Some(me.clone()),
        None => users::find(&s.db, project.id, ident).await?,
    };
    // No account: a code only if this may make one (else the same answer, and nothing sent).
    let (user_id, name) = match &user {
        Some(u) if u.status == "disabled" => return Ok(()),
        Some(u) => (Some(u.id), u.name.clone()),
        None if r.create_user
            && crate::settings::may_sign_up(&settings, r.email.as_deref()).is_ok() =>
        {
            (None, String::new())
        }
        None => return Ok(()),
    };
    let send = if channel == Channel::Email {
        m.email_code.send
    } else {
        CodeSend::Code
    };
    let code = matches!(send, CodeSend::Code | CodeSend::Both)
        .then(random_code)
        .transpose()?;
    let (token, url) = if matches!(send, CodeSend::Link | CodeSend::Both) {
        let base = redirect(s, project, r.redirect_to.as_deref()).await?;
        let token = tokens::generate(LINK_PREFIX).map_err(Error::Internal)?;
        let url = link(&base, "sign_in", &token);
        (Some(token), Some(url))
    } else {
        (None, None)
    };
    challenge(
        s,
        project,
        NewChallenge {
            user: user_id,
            purpose: if mine.is_some() { "confirm" } else { "sign_in" },
            channel: if channel == Channel::Email {
                "email"
            } else {
                "sms"
            },
            destination: &destination,
            code: code.as_deref(),
            link_token: token.as_deref(),
            lasts: Duration::minutes(CODE_MINUTES),
            by: "code",
        },
    )
    .await?;
    crate::send::send(
        s,
        project,
        Message {
            kind,
            channel,
            to: &destination,
            name: &name,
            code: code.as_deref(),
            link: url.as_deref(),
            org: None,
        },
    )
    .await?;
    crate::event(
        &s.db,
        project.id,
        user_id,
        "code_sent",
        if channel == Channel::Email {
            "email"
        } else {
            "sms"
        },
        client.ip.as_deref(),
    )
    .await;
    Ok(())
}

/// The newest live code sent to `destination` for `purpose` (its id, user and hash), with one of
/// its tries used up; with `asked_by`, the newest that account asked for. Counted before the code is compared, so guesses that arrive together don't
/// share a try.
pub(crate) async fn take_try(
    db: &sqlx::PgPool,
    project: Uuid,
    destination: &str,
    purpose: &str,
    asked_by: Option<Uuid>,
) -> Result<Option<(Uuid, Option<Uuid>, Vec<u8>)>> {
    Ok(sqlx::query_as(
        "UPDATE auth.challenges SET tries = tries + 1
          WHERE id = (SELECT id FROM auth.challenges
                       WHERE project_id = $1 AND destination = $2 AND purpose = $3
                         AND used_at IS NULL AND expires_at > now() AND code_hash IS NOT NULL
                         AND ($5::uuid IS NULL OR user_id = $5)
                       ORDER BY created_at DESC LIMIT 1)
            AND used_at IS NULL AND tries < $4
         RETURNING id, user_id, code_hash",
    )
    .bind(project)
    .bind(destination)
    .bind(purpose)
    .bind(CODE_TRIES)
    .bind(asked_by)
    .fetch_optional(db)
    .await?)
}

/// `me` as in [`send_code`].
pub async fn verify(
    s: &AuthState,
    project: &Project,
    me: Option<&(Row, Uuid)>,
    r: VerifyCode,
    client: &Client,
) -> Result<AuthSession> {
    let settings = crate::settings::get(&s.db, project.id).await?;
    // A link: a magic link, or a confirm link.
    if let Some(token) = &r.token {
        let (user, destination, purpose) =
            take_link(s, project, token, &["sign_in", "confirm"]).await?;
        let user = match user {
            Some(u) => u,
            None => {
                new_from_code(s, project, &settings, Some(&destination), None)
                    .await?
                    .id
            }
        };
        // A confirm link goes out with its sign-up, so whoever opens it chose the password.
        let (password, method) = if purpose == "confirm" {
            (Password::Keep, "email_password")
        } else {
            (Password::Drop, "email_code")
        };
        let user = proven(s, project, &settings, user, Address::Email, password).await?;
        return sessions::issue(s, project, &user, method, client).await;
    }
    let code = r
        .code
        .as_deref()
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .ok_or_else(|| Error::invalid("give the code, or the link's token"))?;
    let (destination, method, is_email) = match (&r.email, &r.phone) {
        (Some(e), _) => (users::email(e)?, "email_code", true),
        (None, Some(p)) => (users::phone(p)?, "phone_code", false),
        (None, None) => return Err(Error::invalid("give the email or phone the code went to")),
    };
    if (is_email && !settings.methods.email_code.on)
        || (!is_email && !settings.methods.phone_code.on)
    {
        return Err(off(if is_email {
            "the email code"
        } else {
            "the phone code"
        }));
    }
    let wrong = || Error::invalid("that code isn't right, or it has expired; ask for a new one");
    let mine = if is_email {
        None
    } else {
        confirming(me, &destination)?
    };
    // Several accounts may claim one number: a code confirms it for the one that asked.
    let (purpose, asked_by) = match mine {
        Some(me) => ("confirm", Some(me.id)),
        None => ("sign_in", None),
    };
    let Some((id, user, hash)) =
        take_try(&s.db, project.id, &destination, purpose, asked_by).await?
    else {
        return Err(wrong());
    };
    let given = code_hash(project.id, &destination, code);
    if !bool::from(given.ct_eq(&hash)) {
        crate::event(
            &s.db,
            project.id,
            user,
            "sign_in_failed",
            method,
            client.ip.as_deref(),
        )
        .await;
        return Err(wrong());
    }
    let used =
        sqlx::query("UPDATE auth.challenges SET used_at = now() WHERE id = $1 AND used_at IS NULL")
            .bind(id)
            .execute(&s.db)
            .await?;
    if used.rows_affected() == 0 {
        return Err(wrong());
    }
    let user = match user {
        Some(u) => users::by_id(&s.db, project.id, u).await?,
        None => {
            let (e, p) = if is_email {
                (Some(destination.as_str()), None)
            } else {
                (None, Some(destination.as_str()))
            };
            new_from_code(s, project, &settings, e, p).await?
        }
    };
    let address = if is_email {
        Address::Email
    } else {
        Address::Phone
    };
    let user = proven(s, project, &settings, user.id, address, Password::Drop).await?;
    sessions::issue(s, project, &user, method, client).await
}

/// [`users::confirm`], and into the organization a backend granted the address, if it did.
pub(crate) async fn proven(
    s: &AuthState,
    project: &Project,
    settings: &AuthSettings,
    user: Uuid,
    address: Address,
    password: Password,
) -> Result<Row> {
    let (row, org) = users::confirm(&s.db, project.id, user, address, password).await?;
    if let Some(org) = org
        && let Err(e) =
            crate::orgs::place(&s.db, project.id, &settings.orgs, &org, user, "backend").await
    {
        // Their sign-in doesn't fail over it.
        tracing::warn!(project = %project.slug, %org, error = %e, "a granted organization failed");
    }
    Ok(row)
}

/// A signed-in person's own phone number, given beside their email at sign-up: a code to it makes
/// it theirs. The email comes first. Otherwise whoever signed up with somebody else's could keep
/// a way in that its owner doesn't see.
fn confirming<'a>(me: Option<&'a (Row, Uuid)>, phone: &str) -> Result<Option<&'a Row>> {
    let Some((me, _)) = me.filter(|(me, _)| me.claims_phone(phone)) else {
        return Ok(None);
    };
    if me.email_confirmed_at.is_none() {
        return Err(Error::invalid(
            "confirm your email address first: sign in with a code or link sent there",
        ));
    }
    Ok(Some(me))
}

/// The account a code for someone new makes, when sign-ups allow it.
async fn new_from_code(
    s: &AuthState,
    project: &Project,
    settings: &AuthSettings,
    email: Option<&str>,
    phone: Option<&str>,
) -> Result<Row> {
    crate::settings::may_sign_up(settings, email)?;
    users::insert(
        &s.db,
        project.id,
        New {
            email: email.map(str::to_owned),
            username: None,
            phone: phone.map(str::to_owned),
            name: String::new(),
            org: None,
            role: settings.signup_role.clone(),
            status: "active",
            password_hash: None,
            email_confirmed: email.is_some(),
            phone_confirmed: phone.is_some(),
            created_by: "sign-up".into(),
        },
    )
    .await
}

// --- invites ------------------------------------------------------------------------------------

/// An admin (or the backend) makes a user: with a password, or invited by a link.
pub async fn create(
    s: &AuthState,
    project: &Project,
    r: CreateAuthUser,
    actor: &str,
) -> Result<CreatedAuthUser> {
    let settings = crate::settings::get(&s.db, project.id).await?;
    let email = r.email.as_deref().map(users::email).transpose()?;
    let username = r.username.as_deref().map(users::username).transpose()?;
    let phone = r.phone.as_deref().map(users::phone).transpose()?;
    let org = r.org.as_deref().map(users::org).transpose()?;
    let name = users::name(&r.name)?;
    let password_hash = match r.password.as_deref().filter(|p| !p.is_empty()) {
        Some(p) => Some(check_password(s, &settings, p).await?),
        None => None,
    };
    let invited = password_hash.is_none();
    // Where the invite link goes, before anything is made (no account left behind by a refusal).
    let base = if invited {
        Some(redirect(s, project, r.redirect_to.as_deref()).await?)
    } else {
        None
    };
    let user = users::insert(
        &s.db,
        project.id,
        New {
            email: email.clone(),
            username,
            phone: phone.clone(),
            name,
            org,
            role: r.role.clone(),
            status: if invited { "invited" } else { "active" },
            password_hash,
            email_confirmed: !invited && email.is_some(),
            phone_confirmed: false,
            created_by: actor.into(),
        },
    )
    .await?;
    crate::event(
        &s.db,
        project.id,
        Some(user.id),
        if invited { "invited" } else { "created" },
        actor,
        None,
    )
    .await;
    // With organizations on, the org is a membership (the organization is made if new).
    if let Some(org) = &user.org {
        crate::orgs::place(&s.db, project.id, &settings.orgs, org, user.id, "console").await?;
    }
    if !invited {
        return Ok(CreatedAuthUser {
            user: user.user(),
            invite_url: None,
        });
    }
    let (channel, destination, url) = invite_link(
        s,
        project,
        &settings,
        &user,
        &base.unwrap_or_default(),
        actor,
    )
    .await?;
    if r.send_invite && channel != "none" {
        crate::send::send(
            s,
            project,
            Message {
                kind: Kind::Invite,
                channel: if channel == "email" {
                    Channel::Email
                } else {
                    Channel::Sms
                },
                to: &destination,
                name: &user.name,
                code: None,
                link: Some(&url),
                org: None,
            },
        )
        .await?;
    }
    Ok(CreatedAuthUser {
        user: user.user(),
        invite_url: Some(url),
    })
}

/// An invite link for an account, and where it goes: (channel, destination, link).
pub(crate) async fn invite_link(
    s: &AuthState,
    project: &Project,
    settings: &AuthSettings,
    user: &Row,
    base: &str,
    actor: &str,
) -> Result<(&'static str, String, String)> {
    let token = tokens::generate(LINK_PREFIX).map_err(Error::Internal)?;
    let (channel, destination) = match (&user.email, &user.phone) {
        (Some(e), _) => ("email", e.clone()),
        (None, Some(p)) => ("sms", p.clone()),
        (None, None) => ("none", user.username.clone().unwrap_or_default()),
    };
    challenge(
        s,
        project,
        NewChallenge {
            user: Some(user.id),
            purpose: "invite",
            channel,
            destination: &destination,
            code: None,
            link_token: Some(&token),
            lasts: Duration::days(settings.invite_days.into()),
            by: actor,
        },
    )
    .await?;
    Ok((channel, destination, link(base, "invite", &token)))
}

pub async fn accept_invite(
    s: &AuthState,
    project: &Project,
    r: AcceptInvite,
    client: &Client,
) -> Result<AuthSession> {
    let settings = crate::settings::get(&s.db, project.id).await?;
    let (link, user, _, _) = find_link(s, project, &r.token, &["invite"]).await?;
    let user = users::by_id(
        &s.db,
        project.id,
        user.ok_or_else(|| Error::invalid("this invite has no account"))?,
    )
    .await?;
    let m = &settings.methods;
    let needs_password = (m.email_password.on && user.email.is_some())
        || (m.username_password.on && user.username.is_some());
    // They signed up before, or someone did with their address (`backend::grant`). A password
    // from then isn't known to be theirs.
    let claimed = user.claims_email();
    let hash = match r.password.as_deref().filter(|p| !p.is_empty()) {
        Some(p) => Some(check_password(s, &settings, p).await?),
        None if needs_password && (claimed || user.password_hash.is_none()) => {
            return Err(Error::invalid("choose a password"));
        }
        None => None,
    };
    let name = r.name.as_deref().map(users::name).transpose()?;
    use_link(s, link).await?;
    if claimed {
        proven(
            s,
            project,
            &settings,
            user.id,
            Address::Email,
            Password::Drop,
        )
        .await?;
    }
    sqlx::query(
        "UPDATE auth.users SET status = 'active', password_hash = coalesce($2, password_hash),
                name = coalesce($3, name),
                email_confirmed_at = CASE WHEN email IS NOT NULL THEN coalesce(email_confirmed_at, now()) END,
                phone_confirmed_at = CASE WHEN email IS NULL AND phone IS NOT NULL
                                          THEN coalesce(phone_confirmed_at, now())
                                          ELSE phone_confirmed_at END,
                updated_at = now()
          WHERE id = $1 AND (status = 'invited' OR (status = 'active' AND $4))",
    )
    .bind(user.id)
    .bind(hash)
    .bind(name)
    .bind(claimed || user.password_hash.is_none())
    .execute(&s.db)
    .await?;
    crate::event(
        &s.db,
        project.id,
        Some(user.id),
        "invite_accepted",
        "",
        client.ip.as_deref(),
    )
    .await;
    let user = users::by_id(&s.db, project.id, user.id).await?;
    let method = if user.password_hash.is_some() {
        if user.email.is_some() {
            "email_password"
        } else {
            "username_password"
        }
    } else if user.email.is_some() {
        "email_code"
    } else {
        "phone_code"
    };
    sessions::issue(s, project, &user, method, client).await
}

// --- the signed-in person -----------------------------------------------------------------------

pub async fn update_me(
    s: &AuthState,
    project: &Project,
    user: &Row,
    session: Uuid,
    r: UpdateMe,
) -> Result<Row> {
    if let Some(pw) = r.password.as_deref() {
        let settings = crate::settings::get(&s.db, project.id).await?;
        if user.password_hash.is_some() {
            let current = r.current_password.clone().unwrap_or_default();
            if !password::verify_blocking(current, user.password_hash.clone()).await? {
                return Err(Error::invalid("the current password isn't right"));
            }
        }
        let hash = check_password(s, &settings, pw).await?;
        sqlx::query("UPDATE auth.users SET password_hash = $2, updated_at = now() WHERE id = $1")
            .bind(user.id)
            .bind(hash)
            .execute(&s.db)
            .await?;
        users::end_sessions(&s.db, user.id, Some(session)).await?;
        crate::event(
            &s.db,
            project.id,
            Some(user.id),
            "password_changed",
            "",
            None,
        )
        .await;
    }
    if let Some(n) = r.name.as_deref() {
        sqlx::query("UPDATE auth.users SET name = $2, updated_at = now() WHERE id = $1")
            .bind(user.id)
            .bind(users::name(n)?)
            .execute(&s.db)
            .await?;
    }
    if let Some(m) = r.unsafe_metadata {
        crate::orgs::metadata(&m)?;
        sqlx::query("UPDATE auth.users SET unsafe_metadata = $2, updated_at = now() WHERE id = $1")
            .bind(user.id)
            .bind(sqlx::types::Json(m))
            .execute(&s.db)
            .await?;
    }
    users::by_id(&s.db, project.id, user.id).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redirects_match_exactly_or_by_prefix() {
        assert!(redirect_allowed(
            "https://sac.example.com/*",
            "https://sac.example.com/reset"
        ));
        assert!(!redirect_allowed(
            "https://sac.example.com/*",
            "https://evil.test/sac.example.com/"
        ));
        assert!(redirect_allowed("sac://auth", "sac://auth"));
        assert!(!redirect_allowed("sac://auth", "sac://auth/x"));
        assert_eq!(
            link("https://sac.test/welcome#old", "invite", "fal_x"),
            "https://sac.test/welcome#type=invite&token=fal_x"
        );
    }

    #[test]
    fn codes_are_six_digits() {
        for _ in 0..50 {
            let c = random_code().unwrap();
            assert_eq!(c.len(), 6);
            assert!(c.chars().all(|ch| ch.is_ascii_digit()));
        }
    }
}
