//! OAuth for AI tools (MCP clients such as Claude Code and Codex).
//!
//! 1. The tool calls `/mcp` without a token and gets 401 pointing at
//!    `/.well-known/oauth-protected-resource/mcp` (RFC 9728), which names Floor as the
//!    authorization server.
//! 2. It reads `/.well-known/oauth-authorization-server` (RFC 8414) and registers itself at
//!    `/oauth/register` (RFC 7591) as a platform client: public, PKCE, going back to the person's
//!    computer or to the tool's own callback page.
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
const REGISTRATIONS_PER_HOUR: i64 = 120;
/// … and per client address, in 15 minutes. Hosted tools (Claude, ChatGPT) register once per
/// connection, all of their people from a few addresses.
const REGISTRATIONS_PER_ADDRESS: u32 = 20;
/// Redirect URIs one registration may list (VS Code and Cursor send every one they might use).
const MAX_REDIRECTS: usize = 20;

/// Where a self-registered AI tool may send the browser back to: its own machine (loopback,
/// any port: Claude Code, Codex, Cursor), or one of these tools' own OAuth callbacks (the page,
/// not the whole site). Any other address would let a stranger collect an operator's code.
/// ChatGPT also has one per connection: see [`chatgpt_callback`].
pub const AGENT_CALLBACKS: &[&str] = &[
    "https://claude.ai/api/mcp/auth_callback",
    "https://claude.com/api/mcp/auth_callback",
    "https://chatgpt.com/connector_platform_oauth_redirect",
    "https://chat.openai.com/connector_platform_oauth_redirect",
    // VS Code's pages, which hand the code to the editor on the person's computer.
    "https://vscode.dev/redirect",
    "https://insiders.vscode.dev/redirect",
    // Cursor: the app itself, and its agents on the web.
    "cursor://anysphere.cursor-mcp/oauth/callback",
    "https://www.cursor.com/agents/mcp/oauth/callback",
];

/// ChatGPT's callback for one connection: `https://chatgpt.com/connector/oauth/{id}`.
fn chatgpt_callback(uri: &str) -> bool {
    uri.strip_prefix("https://chatgpt.com/connector/oauth/")
        .is_some_and(|id| {
            (1..=128).contains(&id.len())
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        })
}

/// A loopback address without its port: `http://127.0.0.1/callback` of
/// `http://127.0.0.1:33418/callback`. None for any other address.
fn loopback_without_port(uri: &str) -> Option<String> {
    let rest = uri.strip_prefix("http://")?;
    let (authority, path) = rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()));
    let host = ["localhost", "127.0.0.1", "[::1]"].into_iter().find(|h| {
        authority.strip_prefix(h).is_some_and(|port| {
            port.is_empty()
                || port
                    .strip_prefix(':')
                    .is_some_and(|p| p.parse::<u16>().is_ok())
        })
    })?;
    // `http://localhost` and `http://localhost/` are the same address.
    let path = if path.is_empty() { "/" } else { path };
    Some(format!("http://{host}{path}"))
}

/// Whether an AI tool that registered `registered` may be answered at `uri`: one of those
/// exactly, or a loopback one on another port. Tools listen on whichever port is free that day
/// (RFC 8252 §7.3).
pub(crate) fn redirect_registered(registered: &[String], uri: &str) -> bool {
    registered.iter().any(|r| r == uri)
        || loopback_without_port(uri).is_some_and(|u| {
            registered
                .iter()
                .any(|r| loopback_without_port(r).as_ref() == Some(&u))
        })
}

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
        "https" => AGENT_CALLBACKS.contains(&uri) || chatgpt_callback(uri),
        "cursor" => AGENT_CALLBACKS.contains(&uri),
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
    if r.redirect_uris.is_empty() || r.redirect_uris.len() > MAX_REDIRECTS {
        return Ok(reg_error(
            "invalid_redirect_uri",
            format!("give 1 to {MAX_REDIRECTS} redirect_uris"),
        ));
    }
    // Tools list every address any of their versions might use. Floor keeps those it allows and
    // answers with them (RFC 7591 §3.2.1); a sign-in to one it left out is refused.
    let redirect_uris: Vec<String> = r
        .redirect_uris
        .iter()
        .filter(|uri| {
            uri.len() <= 500
                && validate::redirect_uri(uri, floor::api::ClientKind::Native).is_ok()
                && agent_redirect_ok(uri)
        })
        .cloned()
        .collect();
    if redirect_uris.is_empty() {
        return Ok(reg_error(
            "invalid_redirect_uri",
            format!(
                "an AI tool goes back to this machine (http://127.0.0.1:<port>/…) or to one of {}",
                AGENT_CALLBACKS.join(", ")
            ),
        ));
    }
    // What Floor doesn't do is left out of the answer rather than refused: every AI tool is a
    // public client (PKCE protects the code), and signs in with a code.
    let asks = |list: &[String], what: &str| list.is_empty() || list.iter().any(|x| x == what);
    if !asks(&r.grant_types, "authorization_code") || !asks(&r.response_types, "code") {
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
    .bind(&redirect_uris)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    let body: Value = json!({
        "client_id": client_id,
        "client_name": name,
        "client_id_issued_at": time::OffsetDateTime::now_utc().unix_timestamp(),
        "redirect_uris": redirect_uris,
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
    use super::{agent_redirect_ok, redirect_registered};

    #[test]
    fn ai_tools_go_back_only_to_their_own_callbacks() {
        assert!(agent_redirect_ok("http://127.0.0.1:33418/callback"));
        assert!(agent_redirect_ok("http://localhost:8976/oauth"));
        assert!(agent_redirect_ok("https://claude.ai/api/mcp/auth_callback"));
        assert!(agent_redirect_ok(
            "https://chatgpt.com/connector_platform_oauth_redirect"
        ));
        assert!(agent_redirect_ok(
            "https://chatgpt.com/connector/oauth/aB3_x-9"
        ));
        assert!(agent_redirect_ok("https://vscode.dev/redirect"));
        assert!(agent_redirect_ok(
            "cursor://anysphere.cursor-mcp/oauth/callback"
        ));
        assert!(!agent_redirect_ok("https://chatgpt.com/connector/oauth/"));
        assert!(!agent_redirect_ok(
            "https://chatgpt.com/connector/oauth/a/../../x"
        ));
        assert!(!agent_redirect_ok("https://vscode.dev/redirect?url=x"));
        assert!(!agent_redirect_ok("cursor://someone.else/oauth/callback"));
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

    #[test]
    fn a_loopback_redirect_may_change_its_port_only() {
        let ours = |list: &[&str], uri| {
            let list: Vec<String> = list.iter().map(|s| (*s).to_owned()).collect();
            redirect_registered(&list, uri)
        };
        let local = ["http://localhost/callback", "http://127.0.0.1:33418/"];
        assert!(ours(&local, "http://localhost:3118/callback"));
        assert!(ours(&local, "http://localhost/callback"));
        assert!(ours(&local, "http://127.0.0.1:5000/"));
        assert!(ours(&local, "http://127.0.0.1:5000"));
        // Another path, host or scheme, or something dressed up as a port.
        for other in [
            "http://localhost:3118/other",
            "http://127.0.0.1:3118/callback",
            "https://localhost:3118/callback",
            "http://localhost:3118@evil.example/callback",
            "http://localhost.evil.example/callback",
            "http://localhost:99999/callback",
        ] {
            assert!(!ours(&local, other), "{other}");
        }
        // Only loopback: a hosted callback is matched as it is.
        let hosted = ["https://claude.ai/api/mcp/auth_callback"];
        assert!(ours(&hosted, hosted[0]));
        assert!(!ours(
            &hosted,
            "https://claude.ai:8443/api/mcp/auth_callback"
        ));
    }
}
