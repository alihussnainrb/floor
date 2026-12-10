//! Early access, on Floor's own hosted service only (`[server] hosted`): a self-hosted Floor has
//! no landing page and no strangers asking in, so its routes aren't there. People ask for a Floor
//! account from the landing page; super admins approve them in the console. An approval makes a customer account and emails a one-time link (7 days) to
//! onboarding, where they name their team and make its first project.
//!
//! What new people may do is one setting: `closed` (nobody new), `early_access` (super admins approve
//! each request) or `open` (a request is approved as it arrives).

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Extension, Json, Router};
use floor::api::{CreateOrg, LoginResponse, Org};
use floor_core::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::auth::Principal;
use crate::http::{open_session, signed_in_as, throttle_address};
use crate::{IdentityState, events, orgs, tokens, validate};

/// How long the link in the approval email works.
pub(crate) const ONBOARD_DAYS: i64 = 7;
/// Requests one email may send in the limiter's window (it updates the waiting one).
const ASKS_PER_EMAIL: u32 = 5;

const MODES: [&str; 3] = ["closed", "early_access", "open"];
const DEVICES: [&str; 5] = ["unknown", "under_100", "100_500", "500_2000", "over_2000"];

/// Anyone: use an onboarding link (from an approval or a team invite) and, on the hosted service,
/// ask for early access and see whether Floor takes new people.
pub fn public_router(state: IdentityState) -> Router {
    let router = Router::new()
        // The token travels in the body, never the path: paths end up in access logs.
        .route("/auth/onboard/info", post(onboard_info))
        .route("/auth/onboard/redeem", post(onboard_redeem));
    let router = if state.hosted {
        router
            .route("/early-access", post(ask))
            .route("/early-access/status", get(status))
    } else {
        router
    };
    router.with_state(state)
}

/// Super admins, on the hosted service: the requests and the setting. (A customer makes their
/// team in [`crate::team`].)
pub fn operator_router(state: IdentityState) -> Router {
    if !state.hosted {
        return Router::new();
    }
    Router::new()
        .route("/early-access/requests", get(list))
        .route("/early-access/requests/{id}/approve", post(approve))
        .route("/early-access/requests/{id}/decline", post(decline))
        .route("/early-access/requests/{id}/resend", post(resend))
        .route("/early-access/mode", put(set_mode))
        .with_state(state)
}

// --- the setting -------------------------------------------------------------------------------

pub async fn mode(db: &sqlx::PgPool) -> Result<String> {
    Ok(
        sqlx::query_scalar("SELECT mode FROM identity.signup_settings")
            .fetch_optional(db)
            .await?
            .unwrap_or_else(|| "early_access".into()),
    )
}

async fn status(State(s): State<IdentityState>) -> Result<Json<Value>> {
    Ok(Json(json!({ "mode": mode(&s.db).await? })))
}

#[derive(Deserialize)]
struct SetMode {
    mode: String,
}

async fn set_mode(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    Json(body): Json<SetMode>,
) -> Result<Json<Value>> {
    super_admin(&p)?;
    if !MODES.contains(&body.mode.as_str()) {
        return Err(Error::invalid("mode is closed, early_access or open"));
    }
    sqlx::query(
        "UPDATE identity.signup_settings SET mode = $1, updated_by = $2, updated_at = now()",
    )
    .bind(&body.mode)
    .bind(p.actor())
    .execute(&s.db)
    .await?;
    Ok(Json(json!({ "mode": body.mode })))
}

/// Super admins only (customers never reach these routes; this is belt and braces).
pub(crate) fn super_admin(p: &Principal) -> Result<()> {
    match p {
        Principal::AdminToken | Principal::Operator { .. } => Ok(()),
        _ => Err(Error::forbidden("this is for Floor's super admins")),
    }
}

// --- asking ------------------------------------------------------------------------------------

#[derive(Deserialize)]
struct Ask {
    name: String,
    email: String,
    #[serde(default)]
    company: String,
    #[serde(default)]
    devices: String,
    #[serde(default)]
    building: String,
    #[serde(default)]
    heard: String,
    /// A field people don't see: only bots fill it in.
    #[serde(default)]
    website: String,
}

async fn ask(
    State(s): State<IdentityState>,
    headers: HeaderMap,
    Json(body): Json<Ask>,
) -> Result<(StatusCode, Json<Value>)> {
    let received = (StatusCode::ACCEPTED, Json(json!({ "received": true })));
    throttle_address(&s, &headers).await?;
    if !body.website.trim().is_empty() {
        return Ok(received);
    }
    let mode = mode(&s.db).await?;
    if mode == "closed" {
        return Err(Error::forbidden(
            "Floor isn't taking new people right now; try again soon",
        ));
    }

    let email = validate::normalize_email(&body.email);
    validate::email(&email).map_err(|_| Error::invalid("enter your work email"))?;
    let name = body.name.trim();
    validate::person_name(name).map_err(|_| Error::invalid("enter your name"))?;
    let company = body.company.trim();
    if company.chars().count() > 100 {
        return Err(Error::invalid("the company name is too long (100 at most)"));
    }
    let building = body.building.trim();
    if building.is_empty() {
        return Err(Error::invalid("tell us what you're building"));
    }
    if building.chars().count() > 2000 {
        return Err(Error::invalid(
            "that's a lot to read; say what you're building in 2,000 characters or fewer",
        ));
    }
    let heard: String = body.heard.trim().chars().take(200).collect();
    let devices = if DEVICES.contains(&body.devices.as_str()) {
        body.devices.as_str()
    } else {
        "unknown"
    };
    s.limiter
        .begin(&format!("ask:{email}"), ASKS_PER_EMAIL)
        .await?;

    // Someone with an account already: the same answer, nothing changes.
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM identity.users WHERE email = $1)")
            .bind(&email)
            .fetch_one(&s.db)
            .await?;
    if exists {
        return Ok(received);
    }

    // Asking again updates a waiting request; a decided one stays as it was.
    let row: Option<(Uuid, String, bool)> = sqlx::query_as(
        "INSERT INTO identity.access_requests (id, email, name, company, devices, building, heard)
         VALUES ($1, $2, $3, $4, $5, $6, $7)
         ON CONFLICT (email) DO UPDATE
            SET name = EXCLUDED.name, company = EXCLUDED.company, devices = EXCLUDED.devices,
                building = EXCLUDED.building, heard = EXCLUDED.heard, updated_at = now()
          WHERE identity.access_requests.status = 'waiting'
         RETURNING id, status, xmax = 0",
    )
    .bind(Uuid::now_v7())
    .bind(&email)
    .bind(name)
    .bind(company)
    .bind(devices)
    .bind(building)
    .bind(&heard)
    .fetch_optional(&s.db)
    .await?;
    let Some((id, status, new)) = row else {
        return Ok(received);
    };
    tracing::info!(request = %id, new, "early access asked");

    if mode == "open" && status == "waiting" {
        approve_request(&s, &headers, id, "open sign-ups", "").await?;
    } else if new {
        let text = format!(
            "Hi {name},\n\n\
             Thanks for asking for early access to Floor. We read every request and reply to \
             this address, usually within two working days.\n\n\
             If you'd like to add anything, reply to this email.\n"
        );
        if let Err(e) = send(&s, &email, "We got your request for Floor", &text, &text).await {
            tracing::warn!(error = %e, "couldn't email an early-access receipt");
        }
    }
    Ok(received)
}

/// Send if this Floor can email; otherwise say why not.
pub(crate) async fn send(
    s: &IdentityState,
    to: &str,
    subject: &str,
    text: &str,
    kept: &str,
) -> Result<()> {
    let Some(mailer) = &s.mailer else {
        return Err(Error::invalid("this Floor can't send email"));
    };
    mailer.ready().await?;
    mailer.send(to, subject, text, kept).await
}

// --- super admins: the requests ---------------------------------------------------------

#[derive(Serialize, sqlx::FromRow)]
struct AccessRequest {
    id: Uuid,
    email: String,
    name: String,
    company: String,
    devices: String,
    building: String,
    heard: String,
    status: String,
    note: String,
    decided_by: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    decided_at: Option<OffsetDateTime>,
    user_id: Option<Uuid>,
    /// The team the approved person made, once they have.
    team: Option<String>,
    /// Whether they have used the link from the approval email.
    onboarded: bool,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
}

macro_rules! select_requests {
    ($tail:literal) => {
        concat!(
            "SELECT q.id, q.email, q.name, q.company, q.devices, q.building,
                    q.heard, q.status, q.note, q.decided_by, q.decided_at, q.user_id, q.created_at,
                    o.slug AS team, COALESCE(u.status = 'active', false) AS onboarded
               FROM identity.access_requests q
               LEFT JOIN identity.users u ON u.id = q.user_id
               LEFT JOIN identity.orgs o ON o.id = u.org_id ",
            $tail
        )
    };
}

#[derive(Deserialize)]
struct ListQuery {
    #[serde(default)]
    status: Option<String>,
}

#[derive(Serialize)]
struct Requests {
    mode: String,
    waiting: i64,
    approved: i64,
    declined: i64,
    requests: Vec<AccessRequest>,
}

async fn list(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    Query(q): Query<ListQuery>,
) -> Result<Json<Requests>> {
    super_admin(&p)?;
    let status = q.status.filter(|s| s != "all");
    // Waiting ones oldest first (who has waited longest); decided ones newest first.
    let requests: Vec<AccessRequest> = sqlx::query_as(select_requests!(
        "WHERE $1::text IS NULL OR q.status = $1
          ORDER BY q.status = 'waiting' DESC,
                   CASE WHEN q.status = 'waiting' THEN q.created_at END ASC,
                   COALESCE(q.decided_at, q.created_at) DESC
          LIMIT 500"
    ))
    .bind(status)
    .fetch_all(&s.db)
    .await?;
    let (waiting, approved, declined): (i64, i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE status = 'waiting'),
                count(*) FILTER (WHERE status = 'approved'),
                count(*) FILTER (WHERE status = 'declined')
           FROM identity.access_requests",
    )
    .fetch_one(&s.db)
    .await?;
    Ok(Json(Requests {
        mode: mode(&s.db).await?,
        waiting,
        approved,
        declined,
        requests,
    }))
}

async fn get_request(db: &sqlx::PgPool, id: Uuid) -> Result<AccessRequest> {
    sqlx::query_as(select_requests!("WHERE q.id = $1"))
        .bind(id)
        .fetch_optional(db)
        .await?
        .ok_or_else(|| Error::not_found("request not found"))
}

#[derive(Deserialize, Default)]
struct Approve {
    #[serde(default)]
    note: String,
}

#[derive(Serialize)]
struct Approved {
    request: AccessRequest,
    /// Whether the email with the link went out.
    emailed: bool,
    /// The link, when it couldn't be emailed: send it yourself.
    #[serde(skip_serializing_if = "Option::is_none")]
    link: Option<String>,
}

async fn approve(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    body: axum::body::Bytes,
) -> Result<Json<Approved>> {
    super_admin(&p)?;
    // The body is optional: `{"note": "…"}` or nothing.
    let note = if body.is_empty() {
        String::new()
    } else {
        serde_json::from_slice::<Approve>(&body)
            .map_err(|_| Error::invalid("send {\"note\": \"…\"} or nothing"))?
            .note
    };
    Ok(Json(
        approve_request(&s, &headers, id, &p.actor(), &note).await?,
    ))
}

async fn approve_request(
    s: &IdentityState,
    headers: &HeaderMap,
    id: Uuid,
    actor: &str,
    note: &str,
) -> Result<Approved> {
    let note = note.trim();
    if note.chars().count() > 1000 {
        return Err(Error::invalid("keep the note to 1,000 characters"));
    }
    let mut tx = s.db.begin().await?;
    let row: Option<(String, String, String)> = sqlx::query_as(
        "SELECT email, name, status FROM identity.access_requests WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((email, name, status)) = row else {
        return Err(Error::not_found("request not found"));
    };
    if status != "waiting" {
        return Err(Error::conflict(format!(
            "this request was {status} already"
        )));
    }
    let user_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO identity.users (id, email, name, customer, status)
         VALUES ($1, $2, $3, true, 'invited')",
    )
    .bind(user_id)
    .bind(&email)
    .bind(&name)
    .execute(&mut *tx)
    .await
    .map_err(
        |e| match e.as_database_error().and_then(|d| d.constraint()) {
            Some("users_email_key") => {
                Error::conflict("someone already has an account with this email")
            }
            _ => e.into(),
        },
    )?;
    let token = new_onboard_link(&mut tx, user_id, actor).await?;
    sqlx::query(
        "UPDATE identity.access_requests
            SET status = 'approved', decided_by = $2, decided_at = now(), note = $3,
                user_id = $4, updated_at = now()
          WHERE id = $1",
    )
    .bind(id)
    .bind(actor)
    .bind(note)
    .bind(user_id)
    .execute(&mut *tx)
    .await?;
    events::record(&mut tx, user_id, "early_access_approved", "", actor).await?;
    tx.commit().await?;
    tracing::info!(request = %id, user = %user_id, "early access approved");
    let (emailed, link) = email_onboard_link(s, headers, &email, &name, note, &token).await;
    Ok(Approved {
        request: get_request(&s.db, id).await?,
        emailed,
        link,
    })
}

/// A one-time onboarding link for `user_id`; any earlier one stops working.
pub(crate) async fn new_onboard_link(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    user_id: Uuid,
    actor: &str,
) -> Result<String> {
    sqlx::query(
        "UPDATE identity.links SET expires_at = now()
          WHERE user_id = $1 AND kind = 'onboard' AND used_at IS NULL AND expires_at > now()",
    )
    .bind(user_id)
    .execute(&mut **tx)
    .await?;
    let token = tokens::generate(tokens::LINK_PREFIX)?;
    sqlx::query(
        "INSERT INTO identity.links (id, user_id, kind, token_hash, created_by, expires_at)
         VALUES ($1, $2, 'onboard', $3, $4, $5)",
    )
    .bind(Uuid::now_v7())
    .bind(user_id)
    .bind(tokens::hash(&token))
    .bind(actor)
    .bind(OffsetDateTime::now_utc() + Duration::days(ONBOARD_DAYS))
    .execute(&mut **tx)
    .await?;
    Ok(token)
}

/// Email the onboarding link: whether it went out, and the link when it didn't (for super admins to
/// send themselves).
async fn email_onboard_link(
    s: &IdentityState,
    headers: &HeaderMap,
    email: &str,
    name: &str,
    note: &str,
    token: &str,
) -> (bool, Option<String>) {
    let link = format!(
        "{}/onboard#token={token}",
        crate::signin::console_origin(s, headers)
    );
    let quote = if note.is_empty() {
        String::new()
    } else {
        format!("\"{note}\"\n\n")
    };
    let text = |link: &str| {
        format!(
            "Hi {name},\n\n\
             You asked for early access to Floor, and you're in. Set up how you sign in, name \
             your team and make your first project; it takes about two minutes:\n\n\
             {link}\n\n\
             {quote}\
             The link works once, for {ONBOARD_DAYS} days. If it runs out, reply to this email \
             and we'll send a new one.\n"
        )
    };
    let emailed = match send(
        s,
        email,
        "You're in: your Floor early access",
        &text(&link),
        &text("(the link isn't kept)"),
    )
    .await
    {
        Ok(()) => true,
        Err(e) => {
            tracing::warn!(error = %e, "couldn't email an early-access approval");
            false
        }
    };
    (emailed, (!emailed).then_some(link))
}

/// A new onboarding link for someone approved who hasn't used theirs (lost, or run out).
async fn resend(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Result<Json<Approved>> {
    super_admin(&p)?;
    let actor = p.actor();
    let mut tx = s.db.begin().await?;
    #[derive(sqlx::FromRow)]
    struct Row {
        email: String,
        name: String,
        note: String,
        status: String,
        user_id: Option<Uuid>,
        user_status: Option<String>,
    }
    let row: Option<Row> = sqlx::query_as(
        "SELECT q.email, q.name, q.note, q.status, q.user_id, u.status AS user_status
               FROM identity.access_requests q
               LEFT JOIN identity.users u ON u.id = q.user_id
              WHERE q.id = $1 FOR UPDATE OF q",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(Row {
        email,
        name,
        note,
        status,
        user_id,
        user_status,
    }) = row
    else {
        return Err(Error::not_found("request not found"));
    };
    let user_id = match (status.as_str(), user_id, user_status.as_deref()) {
        ("approved", Some(u), Some("invited")) => u,
        ("approved", Some(_), Some(_)) => {
            return Err(Error::conflict(
                "they've used their link already; they sign in from the console",
            ));
        }
        ("approved", _, _) => return Err(Error::conflict("their account was removed")),
        (other, _, _) => {
            return Err(Error::conflict(format!(
                "this request is {other}: approve it first"
            )));
        }
    };
    let token = new_onboard_link(&mut tx, user_id, &actor).await?;
    events::record(&mut tx, user_id, "onboard_link_sent", "", &actor).await?;
    tx.commit().await?;
    let (emailed, link) = email_onboard_link(&s, &headers, &email, &name, &note, &token).await;
    Ok(Json(Approved {
        request: get_request(&s.db, id).await?,
        emailed,
        link,
    }))
}

async fn decline(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<Uuid>,
) -> Result<Json<AccessRequest>> {
    super_admin(&p)?;
    let done = sqlx::query(
        "UPDATE identity.access_requests
            SET status = 'declined', decided_by = $2, decided_at = now(), updated_at = now()
          WHERE id = $1 AND status = 'waiting'",
    )
    .bind(id)
    .bind(p.actor())
    .execute(&s.db)
    .await?;
    let request = get_request(&s.db, id).await?;
    if done.rows_affected() == 0 {
        return Err(Error::conflict(format!(
            "this request was {} already",
            request.status
        )));
    }
    Ok(Json(request))
}

// --- the link from the approval email -----------------------------------------------------------

#[derive(Deserialize)]
struct OnboardToken {
    token: String,
    #[serde(default)]
    remember: bool,
}

#[derive(Serialize)]
struct OnboardInfo {
    email: String,
    name: String,
    company: String,
    #[serde(with = "time::serde::rfc3339")]
    expires_at: OffsetDateTime,
}

fn link_gone() -> Error {
    Error::not_found(format!(
        "this link was used or has expired (it works once, for {ONBOARD_DAYS} days); \
         reply to the email it came in and we'll send a new one"
    ))
}

async fn onboard_info(
    State(s): State<IdentityState>,
    headers: HeaderMap,
    Json(body): Json<OnboardToken>,
) -> Result<Json<OnboardInfo>> {
    throttle_address(&s, &headers).await?;
    let row: Option<(String, String, Option<String>, OffsetDateTime)> = sqlx::query_as(
        "SELECT u.email, u.name, q.company, l.expires_at
           FROM identity.links l
           JOIN identity.users u ON u.id = l.user_id
           LEFT JOIN identity.access_requests q ON q.user_id = u.id
          WHERE l.token_hash = $1 AND l.kind = 'onboard' AND l.used_at IS NULL
            AND l.expires_at > now() AND u.status <> 'disabled'",
    )
    .bind(tokens::hash(&body.token))
    .fetch_optional(&s.db)
    .await?;
    let (email, name, company, expires_at) = row.ok_or_else(link_gone)?;
    Ok(Json(OnboardInfo {
        email,
        name,
        company: company.unwrap_or_default(),
        expires_at,
    }))
}

async fn onboard_redeem(
    State(s): State<IdentityState>,
    headers: HeaderMap,
    Json(body): Json<OnboardToken>,
) -> Response {
    match redeem(&s, &headers, &body).await {
        Ok((email, res)) => signed_in_as(Json(res).into_response(), &email),
        Err(e) => e.into_response(),
    }
}

async fn redeem(
    s: &IdentityState,
    headers: &HeaderMap,
    body: &OnboardToken,
) -> Result<(String, LoginResponse)> {
    throttle_address(s, headers).await?;
    let mut tx = s.db.begin().await?;
    let row: Option<(Uuid, String)> = sqlx::query_as(
        "UPDATE identity.links l SET used_at = now()
           FROM identity.users u
          WHERE l.token_hash = $1 AND l.kind = 'onboard' AND l.used_at IS NULL
            AND l.expires_at > now() AND u.id = l.user_id AND u.status <> 'disabled'
          RETURNING l.user_id, u.email",
    )
    .bind(tokens::hash(&body.token))
    .fetch_optional(&mut *tx)
    .await?;
    let (user_id, email) = row.ok_or_else(link_gone)?;
    // The link proved the email: the account is theirs now.
    sqlx::query(
        "UPDATE identity.users SET status = 'active', updated_at = now()
          WHERE id = $1 AND status = 'invited'",
    )
    .bind(user_id)
    .execute(&mut *tx)
    .await?;
    events::record(
        &mut tx,
        user_id,
        "onboarding_started",
        "early-access link",
        &email,
    )
    .await?;
    tx.commit().await?;
    let res = open_session(
        s,
        headers,
        user_id,
        &email,
        "early-access link",
        body.remember,
    )
    .await?;
    Ok((email, res))
}

// --- a customer's team -------------------------------------------------------------------------

#[derive(Deserialize)]
pub(crate) struct NewTeam {
    name: String,
    slug: String,
    /// Their own name, if they want to change it.
    #[serde(default)]
    your_name: Option<String>,
}

pub(crate) async fn create_team(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    Json(body): Json<NewTeam>,
) -> Result<(StatusCode, Json<Org>)> {
    let Principal::Member {
        user_id,
        email,
        org_id,
        ..
    } = p
    else {
        return Err(Error::invalid(
            "super admins make teams from Accounts › Teams; this is for new customers",
        ));
    };
    if org_id.is_some() {
        return Err(Error::conflict("you're in a team already"));
    }
    if let Some(n) = &body.your_name {
        validate::person_name(n.trim())?;
    }
    let input = CreateOrg {
        slug: body.slug.trim().to_ascii_lowercase(),
        name: body.name.trim().to_owned(),
    };
    let mut tx = s.db.begin().await?;
    let request: Option<Uuid> =
        sqlx::query_scalar("SELECT id FROM identity.access_requests WHERE user_id = $1")
            .bind(user_id)
            .fetch_optional(&mut *tx)
            .await?;
    let org = orgs::insert(&mut tx, &input, &email, request).await?;
    sqlx::query(
        "UPDATE identity.users SET org_id = $2, team_role = 'owner',
                name = COALESCE($3, name), updated_at = now()
          WHERE id = $1",
    )
    .bind(user_id)
    .bind(org)
    .bind(body.your_name.as_deref().map(str::trim))
    .execute(&mut *tx)
    .await?;
    events::record(&mut tx, user_id, "team_created", &input.slug, &email).await?;
    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(orgs::get(&s.db, &input.slug).await?),
    ))
}
