//! AI tools: MCP clients (Claude Code, Codex, Cursor, Claude, ChatGPT) connected to Floor.
//!
//! An AI tool signs in with OAuth (see [`crate::oauth`]). Its `/oauth/authorize` lands on the
//! console's allow page (`/ai/allow?request=…`), where the person, signed in to the console as
//! usual, says which projects the tool may reach (all of them, now and later, or chosen ones),
//! whether it may only look (`floor:read`) or also change things (`floor:write`), and for how
//! long it stays connected. The code carries those choices to the access token the tool gets.
//! No AI tool ever reads secret values (the API never returns them) or deletes a project
//! (those routes need a console session).
//!
//! - `GET  /ai-tools/requests/{id}`: what's asking, for the allow page;
//! - `POST /ai-tools/requests/{id}/allow`: say yes, with the choices; answers where to go next;
//! - `POST /ai-tools/requests/{id}/cancel`: say no;
//! - `GET  /ai-tools[?everyone=true]`: the connected tools, the caller's or their team's;
//! - `GET  /ai-tools/{id}`: one tool, with what it did (the last 200 calls);
//! - `DELETE /ai-tools/{id}`: disconnect it (its owner, a team owner, or a super admin);
//! - `GET|PUT /ai-tools/rules`: a team's rules (owners change them): hold every tool to look
//!   only, and email the owners when someone connects one.

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use floor_core::{Error, Result};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::IdentityState;
use crate::access_tokens::{AccessToken, Scope};
use crate::auth::Principal;
use crate::{events, tokens};

/// The longest an AI tool may stay connected, in days.
pub const MAX_DAYS: u32 = 90;
/// How long calls are kept.
const CALLS_KEPT_DAYS: i32 = 30;
/// Calls shown on a tool's page.
const CALLS_SHOWN: i64 = 200;

pub fn router(state: IdentityState) -> Router {
    Router::new()
        .route("/ai-tools", get(list))
        .route("/ai-tools/rules", get(rules).put(set_rules))
        .route("/ai-tools/requests/{id}", get(request))
        .route("/ai-tools/requests/{id}/allow", post(allow))
        .route("/ai-tools/requests/{id}/cancel", post(cancel))
        .route("/ai-tools/{id}", get(one).delete(disconnect))
        .with_state(state)
}

/// What the code says about the token an AI tool gets.
pub(crate) struct Grant {
    /// Only these projects; none for all of them, now and later.
    pub projects: Option<Vec<String>>,
    pub days: u32,
}

/// Who may connect an AI tool: a customer in an active team.
pub(crate) async fn who_may_connect(db: &PgPool, user_id: Uuid) -> Result<Option<String>> {
    let row: Option<(bool, bool, Option<bool>)> = sqlx::query_as(
        "SELECT u.operator, u.customer, o.status = 'active'
           FROM identity.users u LEFT JOIN identity.orgs o ON o.id = u.org_id
          WHERE u.id = $1 AND u.status = 'active'",
    )
    .bind(user_id)
    .fetch_optional(db)
    .await?;
    Ok(match row {
        // Super users' AI tools sign in to the admin panel, not here (an operator's account of
        // before is a customer in Floor's own team).
        Some((_, true, Some(true))) => Some("member".to_owned()),
        _ => None,
    })
}

/// Whether `user_id`'s team holds AI tools to look only.
pub(crate) async fn team_look_only(db: &PgPool, user_id: Uuid) -> Result<bool> {
    let rule: Option<bool> = sqlx::query_scalar(
        "SELECT o.ai_tools_look_only FROM identity.users u JOIN identity.orgs o ON o.id = u.org_id
          WHERE u.id = $1 AND u.customer",
    )
    .bind(user_id)
    .fetch_optional(db)
    .await?;
    Ok(rule.unwrap_or(false))
}

/// Which hosted AI tool a callback belongs to; none for a tool on the person's own computer.
fn hosted(redirect_uri: &str) -> Option<&'static str> {
    if redirect_uri.starts_with("https://claude.ai/")
        || redirect_uri.starts_with("https://claude.com/")
    {
        Some("Claude")
    } else if redirect_uri.starts_with("https://chatgpt.com/")
        || redirect_uri.starts_with("https://chat.openai.com/")
    {
        Some("ChatGPT")
    } else if redirect_uri.starts_with("https://www.cursor.com/") {
        Some("Cursor")
    } else {
        None
    }
}

/// Record one call an AI tool made through the MCP server (only for tokens an AI tool got by
/// signing in; personal tokens aren't logged here). Never fails the call.
pub async fn record_call(
    db: &PgPool,
    secret: &str,
    tool: &str,
    method: &str,
    path: &str,
    status: u16,
) {
    let result: Result<()> = async {
        let token: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM identity.access_tokens WHERE token_hash = $1 AND client_id IS NOT NULL",
        )
        .bind(tokens::hash(secret))
        .fetch_optional(db)
        .await?;
        let Some(token) = token else { return Ok(()) };
        let path: String = path.chars().take(300).collect();
        sqlx::query(
            "INSERT INTO identity.ai_tool_calls (token_id, tool, method, path, status)
             VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(token)
        .bind(tool)
        .bind(method)
        .bind(&path)
        .bind(i16::try_from(status).unwrap_or(i16::MAX))
        .execute(db)
        .await?;
        // Now and then, drop what's older than we keep.
        if rand_percent() == 0 {
            sqlx::query(
                "DELETE FROM identity.ai_tool_calls WHERE at < now() - make_interval(days => $1)",
            )
            .bind(CALLS_KEPT_DAYS)
            .execute(db)
            .await?;
        }
        Ok(())
    }
    .await;
    if let Err(e) = result {
        tracing::warn!(error = ?e, "couldn't record an AI tool's call");
    }
}

/// On a request Floor's MCP server makes for its caller, in-process: what the caller's program
/// calls itself. Nobody can send this from outside, or leave it out, so a route can tell an AI
/// tool from its person also when it signed in with a personal token.
#[derive(Clone, Debug)]
pub struct ThroughMcp(pub String);

/// The AI tool that's asking, by name: one that signed in, or whoever calls through the MCP
/// server. None for a person.
pub async fn asking(
    db: &PgPool,
    secret: Option<&str>,
    mcp: Option<&ThroughMcp>,
) -> Result<Option<String>> {
    let name: Option<String> = match secret {
        Some(t) => {
            sqlx::query_scalar(
                "SELECT c.name FROM identity.access_tokens t
                   JOIN identity.oidc_clients c ON c.id = t.client_id
                  WHERE t.token_hash = $1",
            )
            .bind(tokens::hash(t))
            .fetch_optional(db)
            .await?
        }
        None => None,
    };
    Ok(name.or_else(|| mcp.map(|m| m.0.clone())))
}

fn rand_percent() -> u8 {
    let mut b = [0u8; 1];
    let _ = getrandom::fill(&mut b);
    b[0] % 100
}

/// Email a team's owners (not the person themselves) that someone connected an AI tool, when
/// the team wants that. Never fails the sign-in.
pub(crate) async fn tell_owners(s: &IdentityState, user_id: Uuid, tool: &str, token: &AccessToken) {
    let result: Result<()> = async {
        let team: Option<(Uuid, String, bool)> = sqlx::query_as(
            "SELECT o.id, o.name, o.ai_tools_notify FROM identity.users u
               JOIN identity.orgs o ON o.id = u.org_id
              WHERE u.id = $1 AND u.customer",
        )
        .bind(user_id)
        .fetch_optional(&s.db)
        .await?;
        let Some((org_id, team, true)) = team else { return Ok(()) };
        let owners: Vec<String> = sqlx::query_scalar(
            "SELECT email FROM identity.users
              WHERE org_id = $1 AND customer AND team_role = 'owner' AND status = 'active' AND id <> $2",
        )
        .bind(org_id)
        .bind(user_id)
        .fetch_all(&s.db)
        .await?;
        if owners.is_empty() {
            return Ok(());
        }
        let access = match token.scope {
            Scope::Read => "look only",
            Scope::Write => "look and change",
        };
        let reach = match &token.projects {
            Some(p) => p.join(", "),
            None => format!("every project in {team}"),
        };
        let until = token
            .expires_at
            .map(|t| t.date().to_string())
            .unwrap_or_else(|| "until it's disconnected".into());
        let link = format!(
            "{}/ai-tools",
            crate::signin::console_origin(s, &HeaderMap::new())
        );
        let text = format!(
            "{who} connected {tool} to {team} on Floor.\n\n\
             Access: {access}\nProjects: {reach}\nConnected until: {until}\n\n\
             See it, or disconnect it, under AI tools:\n{link}\n",
            who = token.email,
        );
        for to in owners {
            if let Err(e) = crate::early_access::send(
                s,
                &to,
                &format!("{} connected {tool} to {team}", token.email),
                &text,
                &text,
            )
            .await
            {
                tracing::warn!(error = %e, "couldn't email a team owner about an AI tool");
            }
        }
        Ok(())
    }
    .await;
    if let Err(e) = result {
        tracing::warn!(error = ?e, "couldn't tell a team's owners about an AI tool");
    }
}

// --- who's asking ----------------------------------------------------------------------------

struct Caller {
    user_id: Uuid,
    email: String,
    operator: bool,
    org_id: Option<Uuid>,
    owner: bool,
}

/// The person, from a console session: an AI tool's token can't connect more tools.
async fn caller(s: &IdentityState, p: &Principal) -> Result<Caller> {
    let (user_id, email, operator, org_id) = match p {
        Principal::Member {
            user_id,
            email,
            org_id,
            via_token: false,
            ..
        } => (*user_id, email.clone(), false, *org_id),
        _ => {
            return Err(Error::forbidden(
                "sign in to the console with your own account to manage AI tools",
            ));
        }
    };
    let owner = match org_id {
        Some(_) => {
            let role: Option<String> =
                sqlx::query_scalar("SELECT team_role FROM identity.users WHERE id = $1")
                    .bind(user_id)
                    .fetch_one(&s.db)
                    .await?;
            role.as_deref() == Some("owner")
        }
        None => false,
    };
    Ok(Caller {
        user_id,
        email,
        operator,
        org_id,
        owner,
    })
}

#[derive(Serialize, sqlx::FromRow)]
struct ProjectChoice {
    slug: String,
    name: String,
}

/// The projects the caller may hand a tool.
async fn choices(db: &PgPool, c: &Caller) -> Result<Vec<ProjectChoice>> {
    Ok(if c.operator {
        sqlx::query_as("SELECT slug, name FROM core.projects ORDER BY name")
            .fetch_all(db)
            .await?
    } else {
        sqlx::query_as("SELECT slug, name FROM core.projects WHERE org_id = $1 ORDER BY name")
            .bind(c.org_id)
            .fetch_all(db)
            .await?
    })
}

async fn team_name(db: &PgPool, org_id: Option<Uuid>) -> Result<Option<String>> {
    Ok(match org_id {
        Some(id) => {
            sqlx::query_scalar("SELECT name FROM identity.orgs WHERE id = $1")
                .bind(id)
                .fetch_optional(db)
                .await?
        }
        None => None,
    })
}

// --- the allow page --------------------------------------------------------------------------

#[derive(Serialize)]
struct RequestInfo {
    /// The name the tool gave itself (anyone can register one, so it isn't proof).
    client_name: String,
    client_id: String,
    /// `Claude`, `ChatGPT` or `Cursor` for a hosted tool whose callback Floor knows; none for one on
    /// the person's own computer.
    hosted: Option<&'static str>,
    /// Where the answer goes.
    return_to: String,
    return_host: String,
    /// What the tool asked for: `read` or `write`.
    asked: &'static str,
    #[serde(with = "time::serde::rfc3339")]
    expires_at: OffsetDateTime,
    projects: Vec<ProjectChoice>,
    /// The caller's team, for "every project in …"; none for a super admin.
    team: Option<String>,
    /// The team holds AI tools to look only.
    look_only_rule: bool,
    signed_in_as: String,
    max_days: u32,
}

/// A waiting AI tool's sign-in.
async fn waiting(s: &IdentityState, id: Uuid) -> Result<crate::oidc::PendingRequest> {
    let r = crate::oidc::pending(&s.db, id).await?;
    if r.client.project_id.is_some() {
        return Err(Error::not_found("this isn't an AI tool's sign-in"));
    }
    Ok(r)
}

async fn request(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<Uuid>,
) -> Result<Json<RequestInfo>> {
    let c = caller(&s, &p).await?;
    let r = waiting(&s, id).await?;
    if who_may_connect(&s.db, c.user_id).await?.is_none() {
        return Err(Error::forbidden(
            "your account can't connect AI tools; ask your team's owner",
        ));
    }
    Ok(Json(RequestInfo {
        client_name: r.client.name.clone(),
        client_id: r.client.client_id.clone(),
        hosted: hosted(&r.redirect_uri),
        return_host: crate::oidc::host_of(&r.redirect_uri),
        return_to: r.redirect_uri.clone(),
        asked: if r.scope == crate::oauth::WRITE_SCOPE {
            "write"
        } else {
            "read"
        },
        expires_at: r.expires_at,
        projects: choices(&s.db, &c).await?,
        team: team_name(&s.db, c.org_id).await?,
        look_only_rule: team_look_only(&s.db, c.user_id).await?,
        signed_in_as: c.email,
        max_days: MAX_DAYS,
    }))
}

#[derive(Deserialize)]
struct Allow {
    /// Only these projects; none for all of them, now and later.
    projects: Option<Vec<String>>,
    /// `read` or `write`.
    access: String,
    days: u32,
}

#[derive(Serialize)]
struct Next {
    /// Where the browser goes now: back to the tool, with the code.
    redirect: String,
}

async fn allow(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<Uuid>,
    Json(body): Json<Allow>,
) -> Result<Json<Next>> {
    let c = caller(&s, &p).await?;
    let r = waiting(&s, id).await?;
    if who_may_connect(&s.db, c.user_id).await?.is_none() {
        return Err(Error::forbidden(
            "your account can't connect AI tools; ask your team's owner",
        ));
    }
    if !(1..=MAX_DAYS).contains(&body.days) {
        return Err(Error::invalid(format!(
            "an AI tool stays connected 1 to {MAX_DAYS} days"
        )));
    }
    let write = match body.access.as_str() {
        "read" => false,
        "write" => true,
        _ => return Err(Error::invalid("access is read or write")),
    };
    if write && r.scope != crate::oauth::WRITE_SCOPE {
        return Err(Error::invalid(
            "this tool asked to look only; it can't be given more than it asked for",
        ));
    }
    if write && team_look_only(&s.db, c.user_id).await? {
        return Err(Error::forbidden(
            "your team holds AI tools to look only; an owner can change that under AI tools",
        ));
    }
    let projects = match body.projects {
        None => None,
        Some(mut slugs) => {
            slugs.sort();
            slugs.dedup();
            if slugs.is_empty() {
                return Err(Error::invalid("pick at least one project, or all of them"));
            }
            let mine: Vec<String> = choices(&s.db, &c)
                .await?
                .into_iter()
                .map(|p| p.slug)
                .collect();
            if let Some(other) = slugs.iter().find(|s| !mine.contains(s)) {
                return Err(Error::invalid(format!("there's no project {other}")));
            }
            Some(slugs)
        }
    };
    let scope = if write {
        crate::oauth::WRITE_SCOPE
    } else {
        crate::oauth::READ_SCOPE
    };

    let mut tx = s.db.begin().await?;
    let deleted = sqlx::query("DELETE FROM identity.oidc_requests WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    if deleted.rows_affected() == 0 {
        return Err(Error::not_found(
            "this sign-in request was already answered",
        ));
    }
    let code = crate::oidc::issue_code(
        &mut tx,
        &r.client,
        c.user_id,
        &r.redirect_uri,
        scope,
        r.nonce.as_deref(),
        &r.code_challenge,
        OffsetDateTime::now_utc(),
    )
    .await?;
    sqlx::query(
        "UPDATE identity.oidc_codes SET projects = $2, token_days = $3 WHERE code_hash = $1",
    )
    .bind(tokens::hash(&code))
    .bind(&projects)
    .bind(i32::try_from(body.days).unwrap_or(30))
    .execute(&mut *tx)
    .await?;
    events::record(
        &mut tx,
        c.user_id,
        "ai_tool_allowed",
        &format!(
            "{} ({}), {}, {}, {} days",
            r.client.name,
            r.client.client_id,
            if write {
                "look and change"
            } else {
                "look only"
            },
            projects
                .as_ref()
                .map(|p| p.join(", "))
                .unwrap_or_else(|| "all projects".into()),
            body.days
        ),
        &c.email,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(Next {
        redirect: crate::oidc::with_query(
            &r.redirect_uri,
            &[("code", Some(&code)), ("state", r.state.as_deref())],
        ),
    }))
}

async fn cancel(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode> {
    caller(&s, &p).await?;
    waiting(&s, id).await?;
    sqlx::query("DELETE FROM identity.oidc_requests WHERE id = $1")
        .bind(id)
        .execute(&s.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

// --- connected tools -------------------------------------------------------------------------

#[derive(Serialize, sqlx::FromRow)]
struct Tool {
    /// The token's id.
    id: Uuid,
    name: String,
    client_id: String,
    redirect_uri: String,
    #[sqlx(skip)]
    hosted: Option<&'static str>,
    user_id: Uuid,
    email: String,
    person: String,
    /// `read` or `write`.
    scope: String,
    projects: Option<Vec<String>>,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    last_used_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    expires_at: Option<OffsetDateTime>,
    calls_today: i64,
    refused_today: i64,
    #[sqlx(skip)]
    /// The caller may disconnect it.
    can_disconnect: bool,
}

const TOOL_COLUMNS: &str = "t.id, c.name, c.client_id, c.redirect_uris[1] AS redirect_uri,
    u.id AS user_id, u.email, u.name AS person, t.scope, t.projects, t.created_at,
    t.last_used_at, t.expires_at,
    (SELECT count(*) FROM identity.ai_tool_calls k
      WHERE k.token_id = t.id AND k.at > now() - interval '1 day') AS calls_today,
    (SELECT count(*) FROM identity.ai_tool_calls k
      WHERE k.token_id = t.id AND k.at > now() - interval '1 day' AND k.status >= 400) AS refused_today";

const LIVE: &str = "t.client_id IS NOT NULL AND t.revoked_at IS NULL
    AND (t.expires_at IS NULL OR t.expires_at > now()) AND u.status = 'active'";

fn finish(c: &Caller, mut t: Tool) -> Tool {
    t.hosted = hosted(&t.redirect_uri);
    t.can_disconnect = t.user_id == c.user_id || c.operator || c.owner;
    t
}

#[derive(Deserialize)]
struct ListQuery {
    #[serde(default)]
    everyone: bool,
}

#[derive(Serialize)]
struct Listed {
    tools: Vec<Tool>,
    team: Option<String>,
    /// The caller may change the team's rules.
    owner: bool,
}

async fn list(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    Query(q): Query<ListQuery>,
) -> Result<Json<Listed>> {
    let c = caller(&s, &p).await?;
    let sql = format!(
        "SELECT {TOOL_COLUMNS} FROM identity.access_tokens t
           JOIN identity.oidc_clients c ON c.id = t.client_id
           JOIN identity.users u ON u.id = t.user_id
          WHERE {LIVE} AND (
                ($2 = false AND t.user_id = $1)
             OR ($2 AND $3 AND u.operator)
             OR ($2 AND NOT $3 AND u.org_id = $4))
          ORDER BY coalesce(t.last_used_at, t.created_at) DESC"
    );
    let tools: Vec<Tool> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(c.user_id)
        .bind(q.everyone)
        .bind(c.operator)
        .bind(c.org_id)
        .fetch_all(&s.db)
        .await?;
    Ok(Json(Listed {
        tools: tools.into_iter().map(|t| finish(&c, t)).collect(),
        team: team_name(&s.db, c.org_id).await?,
        owner: c.owner,
    }))
}

/// A tool the caller may see: their own, their team's, or (a super admin) any.
async fn visible(s: &IdentityState, c: &Caller, id: Uuid) -> Result<Tool> {
    let sql = format!(
        "SELECT {TOOL_COLUMNS} FROM identity.access_tokens t
           JOIN identity.oidc_clients c ON c.id = t.client_id
           JOIN identity.users u ON u.id = t.user_id
          WHERE t.id = $1 AND {LIVE}
            AND (t.user_id = $2 OR $3 OR u.org_id = $4)"
    );
    let tool: Option<Tool> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(id)
        .bind(c.user_id)
        .bind(c.operator)
        .bind(c.org_id)
        .fetch_optional(&s.db)
        .await?;
    tool.map(|t| finish(c, t))
        .ok_or_else(|| Error::not_found("no AI tool is connected with that id"))
}

#[derive(Serialize, sqlx::FromRow)]
struct Call {
    #[serde(with = "time::serde::rfc3339")]
    at: OffsetDateTime,
    tool: String,
    method: String,
    path: String,
    status: i16,
}

#[derive(Serialize)]
struct OneTool {
    #[serde(flatten)]
    tool: Tool,
    calls: Vec<Call>,
}

async fn one(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<Uuid>,
) -> Result<Json<OneTool>> {
    let c = caller(&s, &p).await?;
    let tool = visible(&s, &c, id).await?;
    let calls = sqlx::query_as(
        "SELECT at, tool, method, path, status FROM identity.ai_tool_calls
          WHERE token_id = $1 ORDER BY at DESC LIMIT $2",
    )
    .bind(id)
    .bind(CALLS_SHOWN)
    .fetch_all(&s.db)
    .await?;
    Ok(Json(OneTool { tool, calls }))
}

async fn disconnect(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode> {
    let c = caller(&s, &p).await?;
    let tool = visible(&s, &c, id).await?;
    if !tool.can_disconnect {
        return Err(Error::forbidden(
            "only the person who connected it, or your team's owners, can disconnect it",
        ));
    }
    sqlx::query(
        "UPDATE identity.access_tokens SET revoked_at = now() WHERE id = $1 AND revoked_at IS NULL",
    )
    .bind(id)
    .execute(&s.db)
    .await?;
    events::record_pool(
        &s.db,
        tool.user_id,
        "ai_tool_disconnected",
        &format!("{} ({})", tool.name, tool.client_id),
        &c.email,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

// --- a team's rules --------------------------------------------------------------------------

#[derive(Serialize, Deserialize, sqlx::FromRow)]
struct Rules {
    /// Every AI tool gets look only, whatever it asks for.
    look_only: bool,
    /// Email the owners when someone connects one.
    notify: bool,
}

async fn rules(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
) -> Result<Json<Rules>> {
    let c = caller(&s, &p).await?;
    let Some(org) = c.org_id else {
        return Ok(Json(Rules {
            look_only: false,
            notify: false,
        }));
    };
    Ok(Json(
        sqlx::query_as(
            "SELECT ai_tools_look_only AS look_only, ai_tools_notify AS notify
               FROM identity.orgs WHERE id = $1",
        )
        .bind(org)
        .fetch_one(&s.db)
        .await?,
    ))
}

async fn set_rules(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    Json(body): Json<Rules>,
) -> Result<Json<Rules>> {
    let c = caller(&s, &p).await?;
    let Some(org) = c.org_id else {
        return Err(Error::invalid("rules are a team's; super admins have none"));
    };
    if !c.owner {
        return Err(Error::forbidden("only your team's owners can change these"));
    }
    sqlx::query(
        "UPDATE identity.orgs SET ai_tools_look_only = $2, ai_tools_notify = $3 WHERE id = $1",
    )
    .bind(org)
    .bind(body.look_only)
    .bind(body.notify)
    .execute(&s.db)
    .await?;
    events::record_pool(
        &s.db,
        c.user_id,
        "ai_tool_rules",
        &format!(
            "look only {}, email owners {}",
            if body.look_only { "on" } else { "off" },
            if body.notify { "on" } else { "off" }
        ),
        &c.email,
    )
    .await;
    Ok(Json(body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosted_tools_are_named_by_their_callback() {
        assert_eq!(
            hosted("https://claude.ai/api/mcp/auth_callback"),
            Some("Claude")
        );
        assert_eq!(
            hosted("https://chatgpt.com/connector_platform_oauth_redirect"),
            Some("ChatGPT")
        );
        assert_eq!(hosted("http://127.0.0.1:53682/callback"), None);
    }
}
