//! End-to-end OIDC flow against a real Postgres (`DATABASE_URL`, see crates/core/tests/api.rs),
//! with routes composed the way floord composes them.

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use floor::api::{CreateProject, RoleDef};
use floor_core::{CoreState, MIGRATOR, SecretBox};
use floor_identity::{AdminToken, IdentityState, require_operator};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

const ADMIN: &str = "test-admin-token-test-admin-token-0000";
const ISSUER: &str = "http://floor.test";
const REDIRECT: &str = "https://sl.example.pk/callback";
// RFC 7636 appendix B.
const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
const CHALLENGE: &str = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";

fn app(db: PgPool) -> Router {
    let secrets = SecretBox::from_base64("BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=").unwrap();
    let identity = IdentityState::new(db.clone(), AdminToken::new(ADMIN), secrets.clone(), ISSUER);
    let v1 = floor_core::http::router(CoreState { db, secrets })
        .nest(
            "/admin",
            floor_identity::http::admin_router(identity.clone()),
        )
        .merge(floor_identity::http::operator_router(identity.clone()))
        .layer(axum::middleware::from_fn_with_state(
            identity.clone(),
            require_operator,
        ))
        .merge(floor_identity::http::public_router(identity.clone()));
    Router::new()
        .merge(floor_identity::oidc::router(identity))
        .nest("/v1", v1)
}

struct Res {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    json: Value,
    text: String,
}

impl Res {
    fn location(&self) -> &str {
        self.headers
            .get(header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
    }
}

async fn send(app: &Router, req: Request<Body>) -> Res {
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    Res {
        status,
        headers,
        json,
        text,
    }
}

fn json_req(method: Method, uri: &str, token: Option<&str>, body: Value) -> Request<Body> {
    let mut b = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json");
    if let Some(t) = token {
        b = b.header("authorization", format!("Bearer {t}"));
    }
    b.body(Body::from(body.to_string())).unwrap()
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

fn form_req(uri: &str, basic: Option<(&str, &str)>, fields: &[(&str, &str)]) -> Request<Body> {
    let body = fields
        .iter()
        .map(|(k, v)| format!("{k}={}", enc(v)))
        .collect::<Vec<_>>()
        .join("&");
    let mut b = Request::builder()
        .method(Method::POST)
        .uri(uri)
        .header("content-type", "application/x-www-form-urlencoded");
    if let Some((id, secret)) = basic {
        b = b.header(
            "authorization",
            format!("Basic {}", STANDARD.encode(format!("{id}:{secret}"))),
        );
    }
    b.body(Body::from(body)).unwrap()
}

fn get(uri: &str, cookie: Option<&str>) -> Request<Body> {
    let mut b = Request::builder().uri(uri);
    if let Some(c) = cookie {
        b = b.header("cookie", c);
    }
    b.body(Body::empty()).unwrap()
}

fn authorize_url(extra: &str) -> String {
    format!(
        "/oauth/authorize?client_id=sl-dashboard&redirect_uri={}&response_type=code&scope=openid%20profile%20email&state=xyz&nonce=n-123&code_challenge={CHALLENGE}&code_challenge_method=S256{extra}",
        enc(REDIRECT)
    )
}

fn query_param(url: &str, key: &str) -> Option<String> {
    url.split_once('?')?.1.split('&').find_map(|kv| {
        let (k, v) = kv.split_once('=')?;
        (k == key).then(|| v.to_owned())
    })
}

fn jwt_claims(token: &str) -> Value {
    let payload = token.split('.').nth(1).unwrap();
    serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).unwrap()).unwrap()
}

async fn seed(db: &PgPool) {
    floor_core::projects::create(
        db,
        CreateProject {
            slug: "sl".into(),
            name: "Street Lights".into(),
            hostnames: vec![],
        },
    )
    .await
    .unwrap();
    let roles = ["admin", "viewer"]
        .iter()
        .map(|r| RoleDef {
            role: (*r).into(),
            description: String::new(),
        })
        .collect();
    floor_identity::roles::set(db, "sl", roles).await.unwrap();
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn web_client_code_flow_with_pkce_refresh_and_sso(db: PgPool) {
    let app = app(db.clone());
    seed(&db).await;
    for (email, roles) in [
        (
            "nadia@lahore.example.pk",
            json!([{ "project": "sl", "role": "viewer" }]),
        ),
        ("nobody@lahore.example.pk", json!([])),
    ] {
        let r = send(
            &app,
            json_req(
                Method::POST,
                "/v1/admin/users",
                Some(ADMIN),
                json!({ "email": email, "name": "Test User", "password": "a long test password", "roles": roles }),
            ),
        )
        .await;
        assert_eq!(r.status, StatusCode::CREATED, "{}", r.text);
    }
    let r = send(
        &app,
        json_req(
            Method::POST,
            "/v1/projects/sl/clients",
            Some(ADMIN),
            json!({
                "client_id": "sl-dashboard", "name": "Street Lights dashboard", "kind": "web",
                "redirect_uris": [REDIRECT], "post_logout_redirect_uris": ["https://sl.example.pk/"]
            }),
        ),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.text);
    assert!(r.json.get("secret").is_none(), "web clients get no secret");

    // Discovery and keys.
    let r = send(&app, get("/.well-known/openid-configuration", None)).await;
    assert_eq!(r.json["issuer"], ISSUER);
    assert_eq!(r.json["code_challenge_methods_supported"], json!(["S256"]));

    // Bad requests: unknown redirect URI can't be redirected to; missing PKCE goes back with an error.
    let bad_redirect =
        authorize_url("").replace(&enc(REDIRECT), &enc("https://evil.example.com/cb"));
    let r = send(&app, get(&bad_redirect, None)).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    let no_pkce = authorize_url("").replace("&code_challenge_method=S256", "");
    let r = send(&app, get(&no_pkce, None)).await;
    assert!(r.location().starts_with(REDIRECT), "{}", r.location());
    assert_eq!(
        query_param(r.location(), "error").as_deref(),
        Some("invalid_request")
    );

    // Not signed in: parked, then the hosted sign-in page.
    let r = send(&app, get(&authorize_url(""), None)).await;
    assert!(r.status.is_redirection());
    let request_id = r
        .location()
        .strip_prefix("/signin?request=")
        .unwrap()
        .to_owned();
    let r = send(&app, get(&format!("/v1/oidc/requests/{request_id}"), None)).await;
    assert_eq!(r.json["project_name"], "Street Lights");
    assert_eq!(r.json["return_host"], "sl.example.pk");

    let login = |email: &str| {
        json_req(
            Method::POST,
            &format!("/v1/oidc/requests/{request_id}/login"),
            None,
            json!({ "email": email, "password": "a long test password" }),
        )
    };
    let r = send(&app, login("nobody@lahore.example.pk")).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "no role in sl: {}", r.text);
    let r = send(&app, login("nadia@lahore.example.pk")).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    let cookie = r.headers[header::SET_COOKIE].to_str().unwrap().to_owned();
    assert!(cookie.starts_with("floor_sso=fss_") && cookie.contains("HttpOnly"));
    let cookie = cookie.split(';').next().unwrap().to_owned();
    let redirect = r.json["redirect"].as_str().unwrap().to_owned();
    assert!(redirect.starts_with(REDIRECT));
    assert_eq!(query_param(&redirect, "state").as_deref(), Some("xyz"));
    let code = query_param(&redirect, "code").unwrap();

    // The parked request is single-use.
    let r = send(&app, login("nadia@lahore.example.pk")).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    // Exchange the code (a wrong verifier first).
    let exchange = |verifier: &str| {
        form_req(
            "/oauth/token",
            None,
            &[
                ("grant_type", "authorization_code"),
                ("code", &code),
                ("redirect_uri", REDIRECT),
                ("client_id", "sl-dashboard"),
                ("code_verifier", verifier),
            ],
        )
    };
    let r = send(
        &app,
        exchange("wrong-verifier-wrong-verifier-wrong-verifier-123"),
    )
    .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert_eq!(r.json["error"], "invalid_grant");
    // The failed attempt spent the code: codes are strictly one-time.
    let r = send(&app, exchange(VERIFIER)).await;
    assert_eq!(r.json["error"], "invalid_grant");

    // SSO: the cookie now gets a code straight away, without the sign-in page.
    let r = send(&app, get(&authorize_url(""), Some(&cookie))).await;
    assert!(r.location().starts_with(REDIRECT), "{}", r.location());
    let code = query_param(r.location(), "code").unwrap();
    let r = send(
        &app,
        form_req(
            "/oauth/token",
            None,
            &[
                ("grant_type", "authorization_code"),
                ("code", &code),
                ("redirect_uri", REDIRECT),
                ("client_id", "sl-dashboard"),
                ("code_verifier", VERIFIER),
            ],
        ),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    assert_eq!(r.headers[header::CACHE_CONTROL], "no-store");
    let access = r.json["access_token"].as_str().unwrap().to_owned();
    let id_token = r.json["id_token"].as_str().unwrap().to_owned();
    let refresh = r.json["refresh_token"].as_str().unwrap().to_owned();

    let id = jwt_claims(&id_token);
    assert_eq!(id["aud"], "sl-dashboard");
    assert_eq!(id["nonce"], "n-123");
    assert_eq!(id["roles"], json!(["viewer"]));
    assert_eq!(id["email"], "nadia@lahore.example.pk");
    assert!(
        floor_identity::keys::verify(&db, &id_token, ISSUER)
            .await
            .is_ok()
    );
    let mut tampered = id_token.clone();
    tampered.pop();
    tampered.push(if id_token.ends_with('A') { 'B' } else { 'A' });
    assert!(
        floor_identity::keys::verify(&db, &tampered, ISSUER)
            .await
            .is_err()
    );
    let r = send(&app, get("/.well-known/jwks.json", None)).await;
    assert_eq!(r.json["keys"][0]["kid"], {
        let h = access.split('.').next().unwrap();
        let header: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(h).unwrap()).unwrap();
        header["kid"].clone()
    });

    // Userinfo.
    let mut req = get("/oauth/userinfo", None);
    req.headers_mut()
        .insert("authorization", format!("Bearer {access}").parse().unwrap());
    let r = send(&app, req).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    assert_eq!(r.json["email"], "nadia@lahore.example.pk");
    assert_eq!(r.json["roles"], json!(["viewer"]));

    // Refresh rotates; replaying the old token kills the whole family, after the few seconds
    // in which it's another tab or a lost answer.
    let refresh_with = |token: &str| {
        form_req(
            "/oauth/token",
            None,
            &[
                ("grant_type", "refresh_token"),
                ("refresh_token", token),
                ("client_id", "sl-dashboard"),
            ],
        )
    };
    let r = send(&app, refresh_with(&refresh)).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    let newer = r.json["refresh_token"].as_str().unwrap().to_owned();
    assert_ne!(newer, refresh);
    let r = send(&app, refresh_with(&refresh)).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    assert_eq!(r.json["refresh_token"], newer, "the same next token");
    assert_eq!(
        jwt_claims(r.json["access_token"].as_str().unwrap())["email"],
        "nadia@lahore.example.pk"
    );
    sqlx::query(
        "UPDATE identity.refresh_tokens SET used_at = used_at - interval '31 seconds'
          WHERE used_at IS NOT NULL",
    )
    .execute(&db)
    .await
    .unwrap();
    let r = send(&app, refresh_with(&refresh)).await;
    assert_eq!(r.json["error"], "invalid_grant");
    let r = send(&app, refresh_with(&newer)).await;
    assert_eq!(
        r.json["error"], "invalid_grant",
        "family revoked after reuse"
    );

    // Two refreshes with one token at the same moment get the same next one. Once that's used
    // too, the first token coming back is a copy, however soon.
    let sign_in = async || {
        let r = send(&app, get(&authorize_url(""), Some(&cookie))).await;
        let code = query_param(r.location(), "code").unwrap();
        let r = send(
            &app,
            form_req(
                "/oauth/token",
                None,
                &[
                    ("grant_type", "authorization_code"),
                    ("code", &code),
                    ("redirect_uri", REDIRECT),
                    ("client_id", "sl-dashboard"),
                    ("code_verifier", VERIFIER),
                ],
            ),
        )
        .await;
        r.json["refresh_token"].as_str().unwrap().to_owned()
    };
    let first = sign_in().await;
    let (a, b) = tokio::join!(
        send(&app, refresh_with(&first)),
        send(&app, refresh_with(&first))
    );
    assert_eq!((a.status, b.status), (StatusCode::OK, StatusCode::OK));
    let second = a.json["refresh_token"].as_str().unwrap().to_owned();
    assert_eq!(b.json["refresh_token"], second);
    let r = send(&app, refresh_with(&second)).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    let third = r.json["refresh_token"].as_str().unwrap().to_owned();
    let r = send(&app, refresh_with(&first)).await;
    assert_eq!(r.json["error"], "invalid_grant");
    let r = send(&app, refresh_with(&third)).await;
    assert_eq!(r.json["error"], "invalid_grant", "the family is revoked");

    // A revoked sign-in gets no grace.
    let first = sign_in().await;
    let r = send(&app, refresh_with(&first)).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    let next = r.json["refresh_token"].as_str().unwrap().to_owned();
    let r = send(
        &app,
        form_req(
            "/oauth/revoke",
            None,
            &[("token", &next), ("client_id", "sl-dashboard")],
        ),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    let r = send(&app, refresh_with(&first)).await;
    assert_eq!(r.json["error"], "invalid_grant");

    // Logout clears the cookie and goes back to the app; the next authorize needs a sign-in.
    let r = send(
        &app,
        get(
            &format!(
                "/oauth/logout?client_id=sl-dashboard&post_logout_redirect_uri={}&state=bye",
                enc("https://sl.example.pk/")
            ),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(r.location(), "https://sl.example.pk/?state=bye");
    assert!(
        r.headers[header::SET_COOKIE]
            .to_str()
            .unwrap()
            .contains("Max-Age=0")
    );
    let r = send(&app, get(&authorize_url(""), Some(&cookie))).await;
    assert!(
        r.location().starts_with("/signin?request="),
        "{}",
        r.location()
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn service_client_credentials(db: PgPool) {
    let app = app(db.clone());
    seed(&db).await;
    let r = send(
        &app,
        json_req(
            Method::POST,
            "/v1/projects/sl/clients",
            Some(ADMIN),
            json!({ "client_id": "sl-backend", "name": "Street Lights API", "kind": "service" }),
        ),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.text);
    let secret = r.json["secret"].as_str().unwrap().to_owned();
    assert!(secret.starts_with("flcs_"));

    let grant = [("grant_type", "client_credentials")];
    let r = send(
        &app,
        form_req("/oauth/token", Some(("sl-backend", "wrong")), &grant),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    assert_eq!(r.json["error"], "invalid_client");

    let r = send(
        &app,
        form_req("/oauth/token", Some(("sl-backend", &secret)), &grant),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    let claims = jwt_claims(r.json["access_token"].as_str().unwrap());
    assert_eq!(claims["sub"], "client:sl-backend");
    assert_eq!(claims["token_use"], "service");
    assert!(r.json.get("refresh_token").is_none());

    // Rotating the secret retires the old one.
    let r = send(
        &app,
        json_req(
            Method::POST,
            "/v1/projects/sl/clients/sl-backend/secret",
            Some(ADMIN),
            json!({}),
        ),
    )
    .await;
    let rotated = r.json["secret"].as_str().unwrap().to_owned();
    let r = send(
        &app,
        form_req("/oauth/token", Some(("sl-backend", &secret)), &grant),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    let r = send(
        &app,
        form_req("/oauth/token", Some(("sl-backend", &rotated)), &grant),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK);

    // Web clients can't use client credentials, and redirect URIs are validated.
    let r = send(
        &app,
        json_req(
            Method::POST,
            "/v1/projects/sl/clients",
            Some(ADMIN),
            json!({ "client_id": "sl-insecure", "name": "X", "kind": "web", "redirect_uris": ["http://sl.example.pk/cb"] }),
        ),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.text);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_web_clients_origin_may_call_the_token_endpoint(db: PgPool) {
    let app = app(db.clone());
    seed(&db).await;
    let r = send(
        &app,
        json_req(
            Method::POST,
            "/v1/projects/sl/clients",
            Some(ADMIN),
            json!({ "client_id": "sl-web", "name": "SL", "kind": "web", "redirect_uris": [REDIRECT] }),
        ),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.text);
    let preflight = |origin: &'static str| {
        Request::builder()
            .method(Method::OPTIONS)
            .uri("/oauth/token")
            .header("origin", origin)
            .header("access-control-request-method", "POST")
            .header("access-control-request-headers", "content-type")
            .body(Body::empty())
            .unwrap()
    };
    let allowed = |r: &Res| {
        r.headers
            .get("access-control-allow-origin")
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned)
    };

    // The client's redirect URI is on https://sl.example.pk: its sign-in page may trade the code.
    let r = send(&app, preflight("https://sl.example.pk")).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert_eq!(allowed(&r).as_deref(), Some("https://sl.example.pk"));
    assert!(
        r.headers["access-control-allow-methods"]
            .to_str()
            .unwrap()
            .contains("POST")
    );
    let post = Request::builder()
        .method(Method::POST)
        .uri("/oauth/token")
        .header("origin", "https://sl.example.pk")
        .header("content-type", "application/x-www-form-urlencoded")
        .body(Body::from(
            "grant_type=authorization_code&code=nope&client_id=sl-web",
        ))
        .unwrap();
    let r = send(&app, post).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.text);
    assert_eq!(allowed(&r).as_deref(), Some("https://sl.example.pk"));

    // Any other origin gets nothing (a look-alike host included).
    for origin in ["https://evil.example", "https://sl.example.pk.evil.example"] {
        let r = send(&app, preflight(origin)).await;
        assert_ne!(r.status, StatusCode::NO_CONTENT, "{origin}");
        assert_eq!(allowed(&r), None, "{origin}");
    }
}
