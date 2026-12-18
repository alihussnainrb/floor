//! OAuth for AI tools (MCP clients such as Claude Code and Codex).
//!
//! 1. The tool calls `/mcp` without a token and gets 401 pointing at
//!    `/.well-known/oauth-protected-resource/mcp` (RFC 9728), which names Floor as the
//!    authorization server.
//! 2. It reads `/.well-known/oauth-authorization-server` (RFC 8414) and registers itself at
//!    `/oauth/register` (RFC 7591) as a platform client: public, PKCE, loopback or https redirect.
//! 3. It opens `/oauth/authorize` in the browser, which lands on the console's allow page
//!    (see [`crate::ai_tools`]): the person, signed in to the console, picks the projects, look
//!    only or look and change, and for how long.
//! 4. `/oauth/token` swaps the code for an access token (`flp_…`) with those choices, which
//!    shows up under AI tools and with the person's other tokens, and can be revoked there.

use axum::extract::State;
use axum::http::StatusCode;
use axum::http::header::CACHE_CONTROL;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use floor_core::{Error, Result};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{IdentityState, validate};

/// Scopes a platform client may ask for.
pub const READ_SCOPE: &str = "floor:read";
pub const WRITE_SCOPE: &str = "floor:write";

/// How long a token from an AI tool's sign-in lasts.
pub const TOKEN_DAYS: u32 = 30;

/// Registrations accepted per hour, from anyone: registering is open to all (RFC 7591), so
/// it's capped, and clients nobody signed in to are pruned after a day.
const REGISTRATIONS_PER_HOUR: i64 = 30;
/// … and per client address.
const REGISTRATIONS_PER_ADDRESS: u32 = 5;

/// Where a self-registered AI tool may send the browser back to: its own machine (loopback,
/// any port: Claude Code, Codex, Cursor), or one of these hosted tools' own OAuth callbacks
/// (the page, not the whole site). Any other https address would let a stranger collect an
/// operator's code.
pub const AGENT_HTTPS_CALLBACKS: &[&str] = &[
    "https://claude.ai/api/mcp/auth_callback",
    "https://claude.com/api/mcp/auth_callback",
    "https://chatgpt.com/connector_platform_oauth_redirect",
    "https://chat.openai.com/connector_platform_oauth_redirect",
];

/// Whether a self-registered client may use `uri`.
pub(crate) fn agent_redirect_ok(uri: &str) -> bool {
    let Some((scheme, rest)) = uri.split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.contains('@') || uri.contains('\\') {
        return false;
    }
    let host = if authority.starts_with('[') {
        authority
            .split(']')
            .next()
            .map(|h| format!("{h}]"))
            .unwrap_or_default()
    } else {
        authority
            .split(':')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase()
    };
    match scheme {
        "http" => matches!(host.as_str(), "localhost" | "127.0.0.1" | "[::1]"),
        // Exactly the callback, without a query or fragment to smuggle anything past it.
        "https" => AGENT_HTTPS_CALLBACKS.contains(&uri),
        _ => false,
    }
}

pub fn router(state: IdentityState) -> Router {
    Router::new()
        .route(
            "/.well-known/oauth-authorization-server",
            get(server_metadata),
        )
        .route(
            "/.well-known/oauth-protected-resource",
            get(resource_metadata),
        )
        .route(
            "/.well-known/oauth-protected-resource/mcp",
            get(resource_metadata),
        )
        .route("/oauth/register", post(register))
        .with_state(state)
}

fn issuer(s: &IdentityState) -> &str {
    s.issuer.trim_end_matches('/')
}

/// The MCP server's address: the resource its tokens are for.
pub fn mcp_resource(s: &IdentityState) -> String {
    format!("{}/mcp", issuer(s))
}

/// The platform scope for what was asked: read-write only when the tool asks for
/// `floor:write`; anything else is read-only.
pub(crate) fn platform_scope(asked: &str) -> &'static str {
    if asked.split_whitespace().any(|s| s == WRITE_SCOPE) {
        WRITE_SCOPE
    } else {
        READ_SCOPE
    }
}

async fn server_metadata(State(s): State<IdentityState>) -> Response {
    let iss = issuer(&s);
    (
        [(CACHE_CONTROL, "public, max-age=3600")],
        Json(json!({
            "issuer": iss,
            "authorization_endpoint": format!("{iss}/oauth/authorize"),
            "token_endpoint": format!("{iss}/oauth/token"),
            "registration_endpoint": format!("{iss}/oauth/register"),
            "revocation_endpoint": format!("{iss}/oauth/revoke"),
            "jwks_uri": format!("{iss}/.well-known/jwks.json"),
            "response_types_supported": ["code"],
            "grant_types_supported": ["authorization_code", "refresh_token", "client_credentials"],
            "code_challenge_methods_supported": ["S256"],
            "token_endpoint_auth_methods_supported": ["none", "client_secret_basic", "client_secret_post"],
            "scopes_supported": [READ_SCOPE, WRITE_SCOPE, "openid", "profile", "email", "offline_access"],
        })),
    )
        .into_response()
}

async fn resource_metadata(State(s): State<IdentityState>) -> Response {
    (
        [(CACHE_CONTROL, "public, max-age=3600")],
        Json(json!({
            "resource": mcp_resource(&s),
            "authorization_servers": [issuer(&s)],
            "scopes_supported": [READ_SCOPE, WRITE_SCOPE],
            "bearer_methods_supported": ["header"],
            "resource_name": "Floor",
        })),
    )
        .into_response()
}

#[derive(Debug, Deserialize)]
struct Registration {
    #[serde(default)]
    redirect_uris: Vec<String>,
    client_name: Option<String>,
    token_endpoint_auth_method: Option<String>,
    #[serde(default)]
    grant_types: Vec<String>,
    #[serde(default)]
    response_types: Vec<String>,
}

/// RFC 7591 error body.
fn reg_error(error: &str, description: impl Into<String>) -> Response {
    (
        StatusCode::BAD_REQUEST,
        Json(json!({ "error": error, "error_description": description.into() })),
    )
        .into_response()
}

async fn register(
    State(s): State<IdentityState>,
    headers: axum::http::HeaderMap,
    Json(r): Json<Registration>,
) -> Response {
    match register_inner(&s, &headers, r).await {
        Ok(res) => res,
        Err(e) => e.into_response(),
    }
}

async fn register_inner(
    s: &IdentityState,
    headers: &axum::http::HeaderMap,
    r: Registration,
) -> Result<Response> {
    if r.redirect_uris.is_empty() || r.redirect_uris.len() > 5 {
        return Ok(reg_error(
            "invalid_redirect_uri",
            "give 1 to 5 redirect_uris",
        ));
    }
    for uri in &r.redirect_uris {
        if uri.len() > 500 {
            return Ok(reg_error(
                "invalid_redirect_uri",
                "a redirect URI is at most 500 characters",
            ));
        }
        if let Err(e) = validate::redirect_uri(uri, floor::api::ClientKind::Native) {
            return Ok(reg_error("invalid_redirect_uri", e.to_string()));
        }
        if !agent_redirect_ok(uri) {
            return Ok(reg_error(
                "invalid_redirect_uri",
                format!(
                    "an AI tool goes back to this machine (http://127.0.0.1:<port>/…) or to one of {}",
                    AGENT_HTTPS_CALLBACKS.join(", ")
                ),
            ));
        }
    }
    if r.token_endpoint_auth_method
        .as_deref()
        .is_some_and(|m| m != "none")
    {
        return Ok(reg_error(
            "invalid_client_metadata",
            "AI tools are public clients: token_endpoint_auth_method is none (PKCE protects the code)",
        ));
    }
    if r.grant_types
        .iter()
        .any(|g| !matches!(g.as_str(), "authorization_code" | "refresh_token"))
        || r.response_types.iter().any(|t| t != "code")
    {
        return Ok(reg_error(
            "invalid_client_metadata",
            "only the authorization_code grant (response_type code) is offered",
        ));
    }
    let cleaned: String = r
        .client_name
        .as_deref()
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_control())
        .take(60)
        .collect();
    let name = match cleaned.trim() {
        "" => "AI tool".to_owned(),
        n => n.to_owned(),
    };
    if let Some(ip) = crate::http::client_address(headers) {
        s.limiter
            .begin(&format!("register:{ip}"), REGISTRATIONS_PER_ADDRESS)
            .await?;
    }
    // Counted and inserted under one lock, so parallel requests can't pass the cap together.
    let mut tx = s.db.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext('identity.oauth.register'))")
        .execute(&mut *tx)
        .await?;
    let recent: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM identity.oidc_clients
          WHERE registered AND created_at > now() - interval '1 hour'",
    )
    .fetch_one(&mut *tx)
    .await?;
    if recent >= REGISTRATIONS_PER_HOUR {
        return Err(Error::TooManyRequests(
            "too many AI tools registered in the last hour; try again later".into(),
        ));
    }
    let id = Uuid::now_v7();
    let client_id = format!("agent-{}", id.simple());
    sqlx::query(
        "INSERT INTO identity.oidc_clients
             (id, project_id, client_id, name, kind, redirect_uris, post_logout_redirect_uris, registered)
         VALUES ($1, NULL, $2, $3, 'native', $4, '{}', true)",
    )
    .bind(id)
    .bind(&client_id)
    .bind(&name)
    .bind(&r.redirect_uris)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    let body: Value = json!({
        "client_id": client_id,
        "client_name": name,
        "client_id_issued_at": time::OffsetDateTime::now_utc().unix_timestamp(),
        "redirect_uris": r.redirect_uris,
        "grant_types": ["authorization_code"],
        "response_types": ["code"],
        "token_endpoint_auth_method": "none",
        "scope": format!("{READ_SCOPE} {WRITE_SCOPE}"),
    });
    let note = floor_core::AuditNote {
        action: Some("oauth.clients.register".into()),
        target: Some(format!("{name} · {client_id}")),
        ..floor_core::AuditNote::default()
    };
    Ok((
        StatusCode::CREATED,
        [(CACHE_CONTROL, "no-store")],
        axum::Extension(note),
        Json(body),
    )
        .into_response())
}

#[cfg(test)]
mod tests {
    use super::agent_redirect_ok;

    #[test]
    fn ai_tools_go_back_only_to_their_own_callbacks() {
        assert!(agent_redirect_ok("http://127.0.0.1:33418/callback"));
        assert!(agent_redirect_ok("http://localhost:8976/oauth"));
        assert!(agent_redirect_ok("https://claude.ai/api/mcp/auth_callback"));
        assert!(agent_redirect_ok(
            "https://chatgpt.com/connector_platform_oauth_redirect"
        ));
        // Another page on an allowed site, a query tacked on, another host: no.
        assert!(!agent_redirect_ok("https://claude.ai/some/page"));
        assert!(!agent_redirect_ok(
            "https://claude.ai/api/mcp/auth_callback?next=x"
        ));
        assert!(!agent_redirect_ok(
            "https://evil.example/api/mcp/auth_callback"
        ));
        assert!(!agent_redirect_ok("http://claude.ai/api/mcp/auth_callback"));
        assert!(!agent_redirect_ok("http://127.0.0.1@evil.example/"));
    }
}
