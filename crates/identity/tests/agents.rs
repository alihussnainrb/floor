//! Access tokens and AI-tool (MCP client) sign-in, against a real Postgres (`DATABASE_URL`).

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use floor_core::{CoreState, MIGRATOR, SecretBox};
use floor_identity::{AdminToken, IdentityState, require_operator};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

const ADMIN: &str = "test-admin-token-test-admin-token-0000";
const ISSUER: &str = "http://floor.test";
const REDIRECT: &str = "http://127.0.0.1:33418/callback";
// RFC 7636 appendix B.
const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
const CHALLENGE: &str = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
const PASSWORD: &str = "correct horse battery";

fn app(db: PgPool) -> Router {
    let secrets = SecretBox::from_base64("BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=").unwrap();
    let identity = IdentityState::new(db.clone(), AdminToken::new(ADMIN), secrets.clone(), ISSUER);
    let v1 = floor_core::http::router(CoreState { db, secrets })
        .nest(
            "/admin",
            floor_identity::http::admin_router(identity.clone()),
        )
        .merge(floor_identity::http::operator_router(identity.clone()))
        // Stands in for the deploys module's: a build's variables, secret ones too.
        .route(
            "/projects/{slug}/build-env",
            axum::routing::get(|| async { "{}" }),
        )
        .layer(axum::middleware::from_fn_with_state(
            identity.clone(),
            require_operator,
        ))
        .merge(floor_identity::http::public_router(identity.clone()));
    Router::new()
        .merge(floor_identity::oidc::router(identity.clone()))
        .merge(floor_identity::oauth::router(identity))
        .nest("/v1", v1)
}

fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

struct Res {
    status: StatusCode,
    location: String,
    json: Value,
}

async fn send(app: &Router, req: Request<Body>) -> Res {
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let location = res
        .headers()
        .get(header::LOCATION)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_owned();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    Res {
        status,
        location,
        json: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    }
}

async fn call(app: &Router, method: Method, uri: &str, token: Option<&str>, body: Value) -> Res {
    let mut b = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json");
    if let Some(t) = token {
        b = b.header("authorization", format!("Bearer {t}"));
    }
    let body = if body.is_null() {
        Body::empty()
    } else {
        Body::from(body.to_string())
    };
    send(app, b.body(body).unwrap()).await
}

async fn form(app: &Router, uri: &str, fields: &[(&str, &str)]) -> Res {
    let body = fields
        .iter()
        .map(|(k, v)| format!("{k}={}", enc(v)))
        .collect::<Vec<_>>()
        .join("&");
    let req = Request::builder()
        .method(Method::POST)
        .uri(uri)
        .header("content-type", "application/x-www-form-urlencoded")
        .body(Body::from(body))
        .unwrap();
    send(app, req).await
}

/// A customer who owns a team (and a product user who isn't one), and the customer's console
/// session. Customers come from early access; here the flag is set directly.
async fn seed(app: &Router, db: &PgPool) -> String {
    let r = call(
        app,
        Method::POST,
        "/v1/admin/orgs",
        Some(ADMIN),
        json!({ "slug": "yarrel", "name": "Yarrel" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.json);
    for (email, org) in [
        ("ayesha@example.com", Some("yarrel")),
        ("bilal@cta.example.pk", None),
    ] {
        let r = call(
            app,
            Method::POST,
            "/v1/admin/users",
            Some(ADMIN),
            json!({ "email": email, "name": "Someone", "org": org, "password": PASSWORD }),
        )
        .await;
        assert_eq!(r.status, StatusCode::CREATED, "{}", r.json);
    }
    sqlx::query(
        "UPDATE identity.users SET customer = true, team_role = 'owner' WHERE email = 'ayesha@example.com'",
    )
    .execute(db)
    .await
    .unwrap();
    let r = call(
        app,
        Method::POST,
        "/v1/auth/login",
        None,
        json!({ "email": "ayesha@example.com", "password": PASSWORD }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.json);
    r.json["token"].as_str().unwrap().to_owned()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn access_tokens_read_write_and_revoke(db: PgPool) {
    let app = app(db.clone());
    let session = seed(&app, &db).await;

    let make = |scope: &'static str| {
        let (app, session) = (app.clone(), session.clone());
        async move {
            let r = call(
                &app,
                Method::POST,
                "/v1/access-tokens",
                Some(&session),
                json!({ "name": format!("{scope} token"), "scope": scope, "expires_in_days": 7 }),
            )
            .await;
            assert_eq!(r.status, StatusCode::CREATED, "{}", r.json);
            (
                r.json["secret"].as_str().unwrap().to_owned(),
                r.json["token"]["id"].as_str().unwrap().to_owned(),
            )
        }
    };
    let (read, _) = make("read").await;
    let (write, write_id) = make("write").await;
    assert!(read.starts_with("flp_"));

    // Read tokens read; only write tokens change things.
    let r = call(&app, Method::GET, "/v1/projects", Some(&read), Value::Null).await;
    assert_eq!(r.status, StatusCode::OK);
    let project = json!({ "slug": "cta", "name": "CTA" });
    let r = call(
        &app,
        Method::POST,
        "/v1/projects",
        Some(&read),
        project.clone(),
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.json);
    let r = call(&app, Method::POST, "/v1/projects", Some(&write), project).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.json);
    // Organisations and what roles grant change only from a session, like accounts.
    let org = json!({ "slug": "cta", "name": "CTA" });
    let r = call(&app, Method::POST, "/v1/admin/orgs", Some(&write), org).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.json);
    let r = call(
        &app,
        Method::PUT,
        "/v1/projects/cta/roles",
        Some(&write),
        json!([]),
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.json);

    // Tokens can't make tokens, and the admin token can't either (it belongs to no one).
    for t in [&write, ADMIN] {
        let r = call(
            &app,
            Method::POST,
            "/v1/access-tokens",
            Some(t),
            json!({ "name": "more", "scope": "write" }),
        )
        .await;
        assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.json);
    }

    // Listed (without secrets), then revoked: it stops at once.
    let r = call(
        &app,
        Method::GET,
        "/v1/access-tokens",
        Some(&read),
        Value::Null,
    )
    .await;
    assert_eq!(r.json.as_array().unwrap().len(), 2);
    assert!(!r.json.to_string().contains(&write));
    let r = call(
        &app,
        Method::DELETE,
        &format!("/v1/access-tokens/{write_id}"),
        Some(&session),
        Value::Null,
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.json);
    let r = call(&app, Method::GET, "/v1/projects", Some(&write), Value::Null).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn access_tokens_reach_only_their_areas_and_projects(db: PgPool) {
    let app = app(db.clone());
    let session = seed(&app, &db).await;
    for slug in ["cta", "sl"] {
        let r = call(
            &app,
            Method::POST,
            "/v1/projects",
            Some(&session),
            json!({ "slug": slug, "name": slug }),
        )
        .await;
        assert_eq!(r.status, StatusCode::CREATED, "{}", r.json);
    }
    let make = |body: Value| {
        let (app, session) = (app.clone(), session.clone());
        async move {
            call(
                &app,
                Method::POST,
                "/v1/access-tokens",
                Some(&session),
                body,
            )
            .await
        }
    };

    // Packages only: nothing else in Floor answers it.
    let r = make(json!({ "name": "publish", "areas": { "packages": "write" } })).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.json);
    assert_eq!(r.json["token"]["areas"], json!({ "packages": "write" }));
    assert_eq!(r.json["token"]["scope"], "write");
    let publish = r.json["secret"].as_str().unwrap().to_owned();
    for path in ["/v1/admin/users", "/v1/projects", "/v1/projects/cta"] {
        let r = call(&app, Method::GET, path, Some(&publish), Value::Null).await;
        assert_eq!(r.status, StatusCode::FORBIDDEN, "{path}: {}", r.json);
        assert!(r.json.to_string().contains("packages"), "{}", r.json);
    }

    // Platform for one project: its own routes, read or written as the area says.
    let r = make(json!({
        "name": "cta settings",
        "areas": { "platform": "write", "watch": "read" },
        "projects": ["cta"],
    }))
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.json);
    assert_eq!(r.json["token"]["projects"], json!(["cta"]));
    let cta = r.json["secret"].as_str().unwrap().to_owned();
    let r = call(
        &app,
        Method::GET,
        "/v1/projects/cta",
        Some(&cta),
        Value::Null,
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.json);
    let rename = json!({ "name": "CTA" });
    let r = call(
        &app,
        Method::PATCH,
        "/v1/projects/cta",
        Some(&cta),
        rename.clone(),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.json);
    // Another project, and routes that aren't one project's, are out of reach.
    let r = call(&app, Method::PATCH, "/v1/projects/sl", Some(&cta), rename).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.json);
    // The project list answers, with only its project; making one is refused.
    let r = call(&app, Method::GET, "/v1/projects", Some(&cta), Value::Null).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.json);
    let slugs: Vec<&str> = r
        .json
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["slug"].as_str().unwrap())
        .collect();
    assert_eq!(slugs, ["cta"]);
    let r = call(
        &app,
        Method::POST,
        "/v1/projects",
        Some(&cta),
        json!({ "slug": "more", "name": "more" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.json);

    // A read-only area: looking is fine, changing isn't.
    let r = make(json!({ "name": "look", "areas": { "platform": "read" } })).await;
    let look = r.json["secret"].as_str().unwrap().to_owned();
    let r = call(&app, Method::GET, "/v1/projects", Some(&look), Value::Null).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.json);
    let r = call(
        &app,
        Method::PATCH,
        "/v1/projects/sl",
        Some(&look),
        json!({ "name": "SL" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.json);

    // A build's variables are secret values: looking isn't enough.
    let build_env = "/v1/projects/sl/build-env";
    for (scope, status) in [("read", StatusCode::FORBIDDEN), ("write", StatusCode::OK)] {
        let r = make(json!({ "name": scope, "areas": { "deploys": scope } })).await;
        let token = r.json["secret"].as_str().unwrap().to_owned();
        let r = call(&app, Method::GET, build_env, Some(&token), Value::Null).await;
        assert_eq!(r.status, status, "{scope}: {}", r.json);
    }

    // No areas at all, an area Floor doesn't have, or a project it doesn't: refused.
    for body in [
        json!({ "name": "none", "areas": {} }),
        json!({ "name": "odd", "areas": { "everything": "write" } }),
        json!({ "name": "ghost", "areas": { "watch": "read" }, "projects": ["nope"] }),
    ] {
        let r = make(body).await;
        assert!(r.status.is_client_error(), "{}", r.json);
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn ai_tools_register_and_sign_in_customers_only(db: PgPool) {
    let app = app(db.clone());
    let session = seed(&app, &db).await;

    // Discovery: the MCP resource points at Floor as its authorization server.
    let r = call(
        &app,
        Method::GET,
        "/.well-known/oauth-protected-resource/mcp",
        None,
        Value::Null,
    )
    .await;
    assert_eq!(r.json["resource"], "http://floor.test/mcp");
    let r = call(
        &app,
        Method::GET,
        "/.well-known/oauth-authorization-server",
        None,
        Value::Null,
    )
    .await;
    assert_eq!(
        r.json["registration_endpoint"],
        "http://floor.test/oauth/register"
    );

    // Registration: public clients with safe redirects only.
    for bad in [
        json!({ "redirect_uris": ["http://evil.example/cb"] }),
        json!({ "redirect_uris": [REDIRECT], "grant_types": ["client_credentials"] }),
        json!({ "redirect_uris": [] }),
    ] {
        let r = call(&app, Method::POST, "/oauth/register", None, bad).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.json);
    }
    let r = call(
        &app,
        Method::POST,
        "/oauth/register",
        None,
        json!({ "client_name": "Claude Code", "redirect_uris": [REDIRECT],
                "token_endpoint_auth_method": "none", "grant_types": ["authorization_code"] }),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.json);
    let client_id = r.json["client_id"].as_str().unwrap().to_owned();

    let authorize = |resource: &str, scope: &str| {
        format!(
            "/oauth/authorize?client_id={client_id}&redirect_uri={}&response_type=code\
             &code_challenge={CHALLENGE}&code_challenge_method=S256&state=s1&scope={}&resource={}",
            enc(REDIRECT),
            enc(scope),
            enc(resource)
        )
    };
    // A token for another resource is refused.
    let r = call(
        &app,
        Method::GET,
        &authorize("https://elsewhere.example/mcp", "floor:read"),
        None,
        Value::Null,
    )
    .await;
    // Shown on Floor's own page, never sent back to the registered redirect (no open redirect).
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(r.location.is_empty(), "{}", r.location);

    // Always Floor's own page (no openid scope needed): the console's allow page.
    let r = call(
        &app,
        Method::GET,
        &authorize("http://floor.test/mcp", "floor:read"),
        None,
        Value::Null,
    )
    .await;
    assert!(
        r.location.starts_with("/ai/allow?request="),
        "{}",
        r.location
    );
    let request = r.location.split("request=").nth(1).unwrap().to_owned();
    let r = call(
        &app,
        Method::GET,
        &format!("/v1/oidc/requests/{request}"),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(r.json["platform"], true);
    assert_eq!(r.json["client_name"], "Claude Code");
    assert_eq!(r.json["scope"], "floor:read");

    // The products' sign-in page can't answer it: a password alone lets no tool in.
    let r = call(
        &app,
        Method::POST,
        &format!("/v1/oidc/requests/{request}/login"),
        None,
        json!({ "email": "ayesha@example.com", "password": PASSWORD, "remember": false }),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.json);

    // A product user can't let an AI tool in; a customer can.
    let allow = |session: Option<String>| {
        let (app, request) = (app.clone(), request.clone());
        async move {
            call(
                &app,
                Method::POST,
                &format!("/v1/ai-tools/requests/{request}/allow"),
                session.as_deref(),
                json!({ "projects": null, "access": "read", "days": 30 }),
            )
            .await
        }
    };
    let r = allow(None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{}", r.json);
    let bilal: uuid::Uuid =
        sqlx::query_scalar("SELECT id FROM identity.users WHERE email LIKE 'bilal%'")
            .fetch_one(&db)
            .await
            .unwrap();
    let mut conn = db.acquire().await.unwrap();
    let bilal = floor_identity::sessions::create(
        &mut conn,
        bilal,
        floor_identity::sessions::Kind::Console,
        false,
        None,
    )
    .await
    .unwrap();
    drop(conn);
    let r = allow(Some(bilal.token)).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.json);
    let r = allow(Some(session.clone())).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.json);
    let redirect = r.json["redirect"].as_str().unwrap().to_owned();
    let code = redirect
        .split("code=")
        .nth(1)
        .unwrap()
        .split('&')
        .next()
        .unwrap()
        .to_owned();

    // The code becomes a read-only access token for the customer.
    let exchange = [
        ("grant_type", "authorization_code"),
        ("code", code.as_str()),
        ("redirect_uri", REDIRECT),
        ("client_id", client_id.as_str()),
        ("code_verifier", VERIFIER),
    ];
    let r = form(&app, "/oauth/token", &exchange).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.json);
    assert_eq!(r.json["scope"], "floor:read");
    assert!(r.json.get("refresh_token").is_none());
    let token = r.json["access_token"].as_str().unwrap().to_owned();
    assert!(token.starts_with("flp_"));
    let r = call(&app, Method::GET, "/v1/auth/me", Some(&token), Value::Null).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.json);
    let r = call(
        &app,
        Method::POST,
        "/v1/admin/orgs",
        Some(&token),
        json!({ "slug": "x", "name": "X" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = call(
        &app,
        Method::GET,
        "/v1/access-tokens?mine=true",
        Some(&token),
        Value::Null,
    )
    .await;
    assert!(
        r.json[0]["name"]
            .as_str()
            .unwrap()
            .starts_with("Claude Code"),
        "{}",
        r.json
    );

    // The same code again: refused, and the token it made stops.
    let r = form(&app, "/oauth/token", &exchange).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    let r = call(&app, Method::GET, "/v1/auth/me", Some(&token), Value::Null).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
}

/// What today's AI tools send when they register, each as its own client does.
#[sqlx::test(migrator = "MIGRATOR")]
async fn ai_tools_register_as_they_come(db: PgPool) {
    let app = app(db.clone());
    let register = |body: Value| {
        let app = app.clone();
        async move { call(&app, Method::POST, "/oauth/register", None, body).await }
    };
    let grants = json!(["authorization_code", "refresh_token"]);
    for (name, uris) in [
        ("Claude", json!(["https://claude.ai/api/mcp/auth_callback"])),
        (
            "ChatGPT",
            json!(["https://chatgpt.com/connector/oauth/aB3x9"]),
        ),
        (
            "Cursor",
            json!([
                "cursor://anysphere.cursor-mcp/oauth/callback",
                "https://www.cursor.com/agents/mcp/oauth/callback",
                "http://localhost:8787/callback"
            ]),
        ),
        (
            "Visual Studio Code",
            json!([
                "https://insiders.vscode.dev/redirect",
                "https://vscode.dev/redirect",
                "http://localhost/",
                "http://127.0.0.1/",
                "http://localhost:33418/",
                "http://127.0.0.1:33418/"
            ]),
        ),
    ] {
        let r = register(json!({
            "client_name": name, "redirect_uris": uris, "grant_types": grants,
            "response_types": ["code"], "token_endpoint_auth_method": "none"
        }))
        .await;
        assert_eq!(r.status, StatusCode::CREATED, "{name}: {}", r.json);
        assert_eq!(r.json["redirect_uris"], uris, "{name}");
    }

    // An address Floor doesn't allow is left out, and a secret isn't given: the answer says so.
    let r = register(json!({
        "client_name": "New tool",
        "redirect_uris": ["https://evil.example/cb", "http://localhost/callback"],
        "token_endpoint_auth_method": "client_secret_post",
        "grant_types": ["authorization_code", "urn:ietf:params:oauth:grant-type:device_code"]
    }))
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.json);
    assert_eq!(
        r.json["redirect_uris"],
        json!(["http://localhost/callback"])
    );
    assert_eq!(r.json["token_endpoint_auth_method"], "none");
    assert!(r.json.get("client_secret").is_none());
    let client_id = r.json["client_id"].as_str().unwrap().to_owned();

    // It signs in from whichever port it listens on today, and never to the one left out.
    let authorize = |redirect: &str| {
        let uri = format!(
            "/oauth/authorize?client_id={client_id}&redirect_uri={}&response_type=code\
             &code_challenge={CHALLENGE}&code_challenge_method=S256&state=s",
            enc(redirect)
        );
        let app = app.clone();
        async move { call(&app, Method::GET, &uri, None, Value::Null).await }
    };
    let r = authorize("http://localhost:51234/callback").await;
    assert!(r.location.starts_with("/ai/allow?request="), "{}", r.json);
    for other in [
        "https://evil.example/cb",
        "http://localhost:51234/elsewhere",
        "http://127.0.0.1:51234/callback",
    ] {
        let r = authorize(other).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{other}");
        assert!(r.location.is_empty(), "{other}: {}", r.location);
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn ai_tools_allow_page_scopes_the_token(db: PgPool) {
    let app = app(db.clone());
    let session = seed(&app, &db).await;
    for slug in ["cta", "sl"] {
        let r = call(
            &app,
            Method::POST,
            "/v1/projects",
            Some(&session),
            json!({ "slug": slug, "name": slug }),
        )
        .await;
        assert_eq!(r.status, StatusCode::CREATED, "{}", r.json);
    }
    let r = call(
        &app,
        Method::POST,
        "/oauth/register",
        None,
        json!({ "client_name": "Cursor", "redirect_uris": [REDIRECT],
                "token_endpoint_auth_method": "none" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.json);
    let client_id = r.json["client_id"].as_str().unwrap().to_owned();
    let start = |scope: &str| {
        let (app, client_id, scope) = (app.clone(), client_id.clone(), scope.to_owned());
        async move {
            let r = call(
                &app,
                Method::GET,
                &format!(
                    "/oauth/authorize?client_id={client_id}&redirect_uri={}&response_type=code\
                     &code_challenge={CHALLENGE}&code_challenge_method=S256&state=s2&scope={}",
                    enc(REDIRECT),
                    enc(&scope)
                ),
                None,
                Value::Null,
            )
            .await;
            r.location
                .strip_prefix("/ai/allow?request=")
                .unwrap_or_else(|| panic!("{}", r.location))
                .to_owned()
        }
    };

    // The page shows who's asking and what for; only a console session can answer it.
    let request = start("floor:read floor:write").await;
    let info = format!("/v1/ai-tools/requests/{request}");
    let r = call(&app, Method::GET, &info, None, Value::Null).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    let r = call(&app, Method::GET, &info, Some(&session), Value::Null).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.json);
    assert_eq!(r.json["client_name"], "Cursor");
    assert_eq!(r.json["asked"], "write");
    assert_eq!(r.json["hosted"], Value::Null);
    assert_eq!(r.json["projects"].as_array().unwrap().len(), 2);

    // Allowed for one project, look and change, a week.
    let allow = format!("/v1/ai-tools/requests/{request}/allow");
    let r = call(
        &app,
        Method::POST,
        &allow,
        Some(&session),
        json!({ "projects": ["nope"], "access": "write", "days": 7 }),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.json);
    let r = call(
        &app,
        Method::POST,
        &allow,
        Some(&session),
        json!({ "projects": ["cta"], "access": "write", "days": 7 }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.json);
    let redirect = r.json["redirect"].as_str().unwrap().to_owned();
    assert!(
        redirect.starts_with(REDIRECT) && redirect.ends_with("&state=s2"),
        "{redirect}"
    );
    let code = redirect
        .split("code=")
        .nth(1)
        .unwrap()
        .split('&')
        .next()
        .unwrap()
        .to_owned();
    // Answered once.
    let r = call(
        &app,
        Method::POST,
        &allow,
        Some(&session),
        json!({ "projects": null, "access": "read", "days": 7 }),
    )
    .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.json);

    let r = form(
        &app,
        "/oauth/token",
        &[
            ("grant_type", "authorization_code"),
            ("code", code.as_str()),
            ("redirect_uri", REDIRECT),
            ("client_id", client_id.as_str()),
            ("code_verifier", VERIFIER),
        ],
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.json);
    assert_eq!(r.json["scope"], "floor:write");
    assert_eq!(r.json["expires_in"], 7 * 86_400);
    let token = r.json["access_token"].as_str().unwrap().to_owned();

    // It reaches cta only, and changes it.
    let r = call(&app, Method::GET, "/v1/projects", Some(&token), Value::Null).await;
    assert_eq!(r.json.as_array().unwrap().len(), 1, "{}", r.json);
    let r = call(
        &app,
        Method::PATCH,
        "/v1/projects/cta",
        Some(&token),
        json!({ "name": "CTA" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.json);
    let r = call(
        &app,
        Method::PATCH,
        "/v1/projects/sl",
        Some(&token),
        json!({ "name": "SL" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.json);

    // What the allow page says it never does, however much it was allowed: read secret values
    // or delete a project. The person can, in the console.
    let build_env = "/v1/projects/cta/build-env";
    let r = call(&app, Method::GET, build_env, Some(&token), Value::Null).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.json);
    let r = call(
        &app,
        Method::DELETE,
        "/v1/projects/cta",
        Some(&token),
        Value::Null,
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.json);
    let r = call(&app, Method::GET, build_env, Some(&session), Value::Null).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.json);

    // Listed under AI tools; the token itself can't manage AI tools.
    let r = call(&app, Method::GET, "/v1/ai-tools", Some(&token), Value::Null).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.json);
    let r = call(
        &app,
        Method::GET,
        "/v1/ai-tools",
        Some(&session),
        Value::Null,
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.json);
    let tools = r.json["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0]["name"], "Cursor");
    assert_eq!(tools[0]["projects"], json!(["cta"]));
    assert_eq!(tools[0]["scope"], "write");
    let id = tools[0]["id"].as_str().unwrap().to_owned();

    // A tool that asked to look only can't be given more; cancelling leaves nothing waiting.
    let request = start("floor:read").await;
    let r = call(
        &app,
        Method::POST,
        &format!("/v1/ai-tools/requests/{request}/allow"),
        Some(&session),
        json!({ "projects": null, "access": "write", "days": 30 }),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.json);
    let r = call(
        &app,
        Method::POST,
        &format!("/v1/ai-tools/requests/{request}/cancel"),
        Some(&session),
        Value::Null,
    )
    .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.json);
    let r = call(
        &app,
        Method::GET,
        &format!("/v1/ai-tools/requests/{request}"),
        Some(&session),
        Value::Null,
    )
    .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.json);

    // Disconnecting stops it at once.
    let r = call(
        &app,
        Method::DELETE,
        &format!("/v1/ai-tools/{id}"),
        Some(&session),
        Value::Null,
    )
    .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.json);
    let r = call(&app, Method::GET, "/v1/auth/me", Some(&token), Value::Null).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
}
