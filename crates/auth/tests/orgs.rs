//! Organizations against a real Postgres (`DATABASE_URL`): people make them, invite each
//! other, change roles, verify domains and switch between them, and their tokens say which one
//! is active and what their role there allows.

use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use axum::{Extension, Router};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use floor_auth::send::{Kind, Sent};
use floor_auth::{AuthState, Outbox};
use floor_core::{MIGRATOR, SecretBox};
use floor_identity::Principal;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

struct T {
    app: Router,
    state: AuthState,
    outbox: Outbox,
    key: String,
}

impl T {
    async fn call(
        &self,
        method: Method,
        uri: &str,
        bearer: Option<&str>,
        body: Value,
    ) -> (StatusCode, Value) {
        let mut b = Request::builder()
            .method(method)
            .uri(uri)
            .header("content-type", "application/json")
            .header("apikey", &self.key);
        if let Some(t) = bearer {
            b = b.header("authorization", format!("Bearer {t}"));
        }
        let res = self
            .app
            .clone()
            .oneshot(b.body(Body::from(body.to_string())).unwrap())
            .await
            .unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    /// The app's API, as `who`.
    async fn app(
        &self,
        method: Method,
        path: &str,
        who: Option<&str>,
        body: Value,
    ) -> (StatusCode, Value) {
        self.call(method, &format!("/auth/v1/sac{path}"), who, body)
            .await
    }

    async fn admin(&self, method: Method, path: &str, body: Value) -> (StatusCode, Value) {
        self.call(method, &format!("/projects/sac/auth{path}"), None, body)
            .await
    }

    fn last(&self, kind: Kind) -> Sent {
        self.outbox
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|m| m.kind == kind)
            .cloned()
            .expect("a message of that kind")
    }

    /// Signs someone up with a password; their session.
    async fn sign_up(&self, email: &str, name: &str) -> Value {
        let (status, up) = self
            .app(
                Method::POST,
                "/signup",
                None,
                json!({ "email": email, "password": "hunter22hunter", "name": name }),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{up}");
        up["session"].clone()
    }

    async fn refresh(&self, session: &Value) -> Value {
        let (status, next) = self
            .app(
                Method::POST,
                "/token",
                None,
                json!({ "grant_type": "refresh_token", "refresh_token": session["refresh_token"] }),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{next}");
        next
    }
}

fn token_of(link: &str) -> String {
    link.split("token=").nth(1).unwrap().to_owned()
}

fn claims(jwt: &Value) -> Value {
    let p = jwt.as_str().unwrap().split('.').nth(1).unwrap();
    serde_json::from_slice(&URL_SAFE_NO_PAD.decode(p).unwrap()).unwrap()
}

fn access(session: &Value) -> String {
    session["access_token"].as_str().unwrap().to_owned()
}

fn settings(orgs: Value) -> Value {
    json!({
        "methods": {
            "email_password": { "on": true, "confirm_email": false, "min_length": 10 },
            "email_code": { "on": true, "send": "code" },
        },
        "signup": "open", "signup_role": "resident",
        "session_days": 30, "access_minutes": 60, "invite_days": 7,
        "orgs": orgs,
    })
}

async fn setup(db: PgPool) -> T {
    let secrets = SecretBox::from_base64("BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=").unwrap();
    floor_identity::keys::ensure_active(&db, &secrets)
        .await
        .unwrap();
    let project = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO core.projects (id, slug, name) VALUES ($1, 'sac', 'Smart Access Control')",
    )
    .bind(project)
    .execute(&db)
    .await
    .unwrap();
    for role in ["admin", "guard", "resident"] {
        sqlx::query("INSERT INTO identity.project_roles (project_id, role) VALUES ($1, $2)")
            .bind(project)
            .bind(role)
            .execute(&db)
            .await
            .unwrap();
    }
    let outbox: Outbox = Arc::new(Mutex::new(Vec::new()));
    let s = AuthState::new(db, secrets, "http://floor.test", None).with_outbox(outbox.clone());
    let app = floor_auth::http::router(s.clone()).merge(
        floor_auth::admin::operator_router(s.clone()).layer(Extension(Principal::AdminToken)),
    );
    let mut t = T {
        app,
        state: s,
        outbox,
        key: String::new(),
    };
    let (status, keys) = t.admin(Method::GET, "/keys", Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    t.key = keys["publishable_key"].as_str().unwrap().to_owned();
    let (status, _) = t
        .admin(
            Method::PUT,
            "/redirect-urls",
            json!({ "urls": [{ "url": "https://sac.test/*" }] }),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    t
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn organizations_are_off_until_turned_on(db: PgPool) {
    let t = setup(db).await;
    let (status, s) = t.admin(Method::PUT, "/settings", settings(json!({}))).await;
    assert_eq!(status, StatusCode::OK, "{s}");
    assert_eq!(s["orgs"]["on"], json!(false));
    assert_eq!(s["orgs"]["creator_role"], json!("admin"));
    let (_, public) = t.app(Method::GET, "/settings", None, Value::Null).await;
    assert_eq!(public["orgs"], Value::Null);
    let session = t.sign_up("ayesha@example.com", "Ayesha").await;
    let c = claims(&session["access_token"]);
    assert_eq!(c["org"], Value::Null);
    assert!(c.get("org_id").is_none());
    let who = access(&session);
    let (status, _) = t
        .app(Method::GET, "/user/orgs", Some(&who), Value::Null)
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = t
        .app(
            Method::POST,
            "/orgs",
            Some(&who),
            json!({ "name": "Gulberg Residency" }),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    // The console can set roles up before turning them on.
    let (status, roles) = t.admin(Method::GET, "/roles", Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    let keys: Vec<&str> = roles["roles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["key"].as_str().unwrap())
        .collect();
    assert_eq!(keys, ["admin", "member"]);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn people_make_organizations_invite_and_switch(db: PgPool) {
    use floor_auth::backend::{self, Grant};
    let t = setup(db.clone()).await;
    let (status, s) = t
        .admin(Method::PUT, "/settings", settings(json!({ "on": true })))
        .await;
    assert_eq!(status, StatusCode::OK, "{s}");
    let (_, public) = t.app(Method::GET, "/settings", None, Value::Null).await;
    assert_eq!(
        public["orgs"],
        json!({ "noun": "organization", "allow_create": true, "required": false })
    );

    // A custom permission and role, beside admin and member.
    let (status, p) = t
        .admin(
            Method::POST,
            "/permissions",
            json!({ "key": "gates:open", "name": "Open gates" }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{p}");
    let (status, _) = t
        .admin(
            Method::POST,
            "/permissions",
            json!({ "key": "sys:members:manage" }),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "sys: is Floor's");
    let (status, guard) = t
        .admin(
            Method::POST,
            "/roles",
            json!({ "key": "guard", "name": "Guard", "permissions": ["gates:open", "sys:members:read"] }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{guard}");
    let (status, _) = t
        .admin(
            Method::POST,
            "/roles",
            json!({ "key": "warden", "permissions": ["gates:fly"] }),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "no such permission"
    );
    // The creator role must be able to run the organization.
    let (status, _) = t
        .admin(
            Method::PUT,
            "/settings",
            settings(json!({ "on": true, "creator_role": "guard" })),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // Ayesha makes an organization: she's its admin. Her session isn't in it until she says.
    let ayesha = t.sign_up("ayesha@example.com", "Ayesha").await;
    assert_eq!(claims(&ayesha["access_token"])["org"], Value::Null);
    let a = access(&ayesha);
    let (status, m) = t
        .app(
            Method::POST,
            "/orgs",
            Some(&a),
            json!({ "name": "Gulberg Residency" }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{m}");
    assert_eq!(m["org"]["slug"], json!("gulberg-residency"));
    assert_eq!(m["role"], json!("admin"));
    assert!(m["org"].get("private_metadata").is_none());
    let (status, _) = t
        .app(
            Method::POST,
            "/orgs",
            Some(&a),
            json!({ "name": "X", "private_metadata": { "plan": "free" } }),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "metadata is the backend's");
    let (status, switched) = t
        .app(
            Method::POST,
            "/session/org",
            Some(&a),
            json!({ "org": "gulberg-residency" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{switched}");
    let c = claims(&switched["access_token"]);
    assert_eq!(c["org"], json!("gulberg-residency"));
    assert_eq!(c["org_role"], json!("admin"));
    assert_eq!(c["org_id"], m["org"]["id"]);
    assert!(
        c["org_permissions"]
            .as_array()
            .unwrap()
            .contains(&json!("sys:members:manage"))
    );
    assert_eq!(switched["org"]["role"], json!("admin"));
    // A refresh keeps the choice.
    let ayesha = t.refresh(&ayesha).await;
    assert_eq!(
        claims(&ayesha["access_token"])["org"],
        json!("gulberg-residency")
    );
    let a = access(&ayesha);

    // She invites Imran as a guard: the app never sees the link, the email has it.
    let (status, inv) = t
        .app(
            Method::POST,
            "/orgs/gulberg-residency/invitations",
            Some(&a),
            json!({ "email": "Imran@Example.com", "role": "guard" }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{inv}");
    assert_eq!(inv["url"], Value::Null);
    assert_eq!(inv["invitation"]["invited_by"], json!("Ayesha"));
    let sent = t.last(Kind::OrgInvite);
    assert_eq!(sent.to, "imran@example.com");
    let link = sent.link.unwrap();
    assert!(
        link.starts_with("https://sac.test/#type=org_invite&token=fai_"),
        "{link}"
    );

    // Imran has no account: the link makes one, signs him in, in the organization.
    let (status, joined) = t
        .app(
            Method::POST,
            "/invitations/accept",
            None,
            json!({ "token": token_of(&link), "password": "hunter22hunter", "name": "Imran" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{joined}");
    assert_eq!(joined["membership"]["role"], json!("guard"));
    let c = claims(&joined["session"]["access_token"]);
    assert_eq!(c["org"], json!("gulberg-residency"));
    assert_eq!(c["org_role"], json!("guard"));
    assert_eq!(
        c["org_permissions"],
        json!(["gates:open", "sys:members:read"])
    );
    assert_eq!(c["roles"], json!(["resident"]));
    let imran = joined["session"].clone();
    let i = access(&imran);
    let imran_id = imran["user"]["id"].as_str().unwrap().to_owned();
    let ayesha_id = ayesha["user"]["id"].as_str().unwrap().to_owned();
    let (status, _) = t
        .app(
            Method::POST,
            "/invitations/accept",
            None,
            json!({ "token": token_of(&link) }),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "used once");

    // A guard may see the members, not invite or change roles.
    let (status, members) = t
        .app(
            Method::GET,
            "/orgs/gulberg-residency/members",
            Some(&i),
            Value::Null,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(members.as_array().unwrap().len(), 2);
    let (status, _) = t
        .app(
            Method::POST,
            "/orgs/gulberg-residency/invitations",
            Some(&i),
            json!({ "email": "sara@example.com" }),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = t
        .app(
            Method::PATCH,
            &format!("/orgs/gulberg-residency/members/{ayesha_id}"),
            Some(&i),
            json!({ "role": "member" }),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // The console's list of users says where each of them belongs, and as what.
    let (status, users) = t.admin(Method::GET, "/users", Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    let listed = users["users"]
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["id"] == json!(ayesha_id))
        .unwrap();
    assert_eq!(listed["orgs"][0]["slug"], json!("gulberg-residency"));
    assert!(listed["orgs"][0]["role"].is_string());

    // Ayesha is the last who can manage members: she can't step down or leave yet.
    let (status, _) = t
        .app(
            Method::PATCH,
            &format!("/orgs/gulberg-residency/members/{ayesha_id}"),
            Some(&a),
            json!({ "role": "member" }),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = t
        .app(
            Method::DELETE,
            &format!("/orgs/gulberg-residency/members/{ayesha_id}"),
            Some(&a),
            Value::Null,
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, promoted) = t
        .app(
            Method::PATCH,
            &format!("/orgs/gulberg-residency/members/{imran_id}"),
            Some(&a),
            json!({ "role": "admin" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{promoted}");
    // The new role reaches Imran's token at its next refresh.
    let imran = t.refresh(&imran).await;
    assert_eq!(claims(&imran["access_token"])["org_role"], json!("admin"));
    let i = access(&imran);
    let (status, _) = t
        .app(
            Method::DELETE,
            &format!("/orgs/gulberg-residency/members/{ayesha_id}"),
            Some(&a),
            Value::Null,
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "she leaves");
    let ayesha = t.refresh(&ayesha).await;
    assert_eq!(claims(&ayesha["access_token"])["org"], Value::Null);
    let a = access(&ayesha);
    let (status, _) = t
        .app(
            Method::GET,
            "/orgs/gulberg-residency",
            Some(&a),
            Value::Null,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "not hers any more");

    // Many to many: Imran makes a second one; he's in both.
    let (status, dha) = t
        .app(
            Method::POST,
            "/orgs",
            Some(&i),
            json!({ "name": "DHA Lahore", "slug": "dha" }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{dha}");
    let (_, mine) = t
        .app(Method::GET, "/user/orgs", Some(&i), Value::Null)
        .await;
    let slugs: Vec<&str> = mine
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["org"]["slug"].as_str().unwrap())
        .collect();
    assert_eq!(slugs, ["gulberg-residency", "dha"]);

    // DHA verifies its domain by a code to an address at it, with auto-invite on.
    let (status, d) = t
        .app(
            Method::POST,
            "/orgs/dha/domains",
            Some(&i),
            json!({ "domain": "@Example.com", "enrollment": "auto_invite" }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{d}");
    assert_eq!(d["verified"], json!(false));
    let verify = format!("/orgs/dha/domains/{}/verify", d["id"].as_str().unwrap());
    let (status, _) = t
        .app(
            Method::POST,
            &verify,
            Some(&i),
            json!({ "email": "imran@elsewhere.pk" }),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "not at the domain"
    );
    let (status, _) = t
        .app(
            Method::POST,
            &verify,
            Some(&i),
            json!({ "email": "imran@example.com" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let code = t.last(Kind::DomainCode).code.unwrap();
    let (status, _) = t
        .app(
            Method::POST,
            &verify,
            Some(&i),
            json!({ "email": "imran@example.com", "code": "000000" }),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, d) = t
        .app(
            Method::POST,
            &verify,
            Some(&i),
            json!({ "email": "imran@example.com", "code": code }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{d}");
    assert_eq!(d["verified"], json!(true));
    assert_eq!(d["verified_by"], json!("email:imran@example.com"));

    // Another organization may claim it, but not have it verified too.
    let (_, g) = t
        .admin(
            Method::POST,
            "/orgs/gulberg-residency/domains",
            json!({ "domain": "example.com" }),
        )
        .await;
    let (status, _) = t
        .admin(
            Method::PATCH,
            &format!(
                "/orgs/gulberg-residency/domains/{}",
                g["id"].as_str().unwrap()
            ),
            json!({ "verified": true }),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Sara signs in by an email code at that domain: she's invited, and accepts in the app.
    let (status, _) = t
        .app(
            Method::POST,
            "/code",
            None,
            json!({ "email": "sara@example.com", "create_user": true }),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let code = t.last(Kind::EmailCode).code.unwrap();
    let (status, sara) = t
        .app(
            Method::POST,
            "/verify",
            None,
            json!({ "email": "sara@example.com", "code": code }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{sara}");
    let s = access(&sara);
    let (_, invites) = t
        .app(Method::GET, "/user/invitations", Some(&s), Value::Null)
        .await;
    assert_eq!(invites.as_array().unwrap().len(), 1, "{invites}");
    assert_eq!(invites[0]["org_slug"], json!("dha"));
    assert_eq!(invites[0]["invited_by"], json!("domain"));
    let (status, m) = t
        .app(
            Method::POST,
            &format!(
                "/user/invitations/{}/accept",
                invites[0]["id"].as_str().unwrap()
            ),
            Some(&s),
            Value::Null,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{m}");
    assert_eq!(m["role"], json!("member"));
    // A new sign-in starts in the organization used last.
    let (status, again) = t
        .app(
            Method::POST,
            "/token",
            None,
            json!({ "grant_type": "password", "email": "imran@example.com", "password": "hunter22hunter" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{again}");
    assert_eq!(
        claims(&again["access_token"])["org"],
        json!("gulberg-residency"),
        "the one Imran joined last; making DHA didn't switch him"
    );
    let (status, _) = t
        .app(
            Method::POST,
            "/session/org",
            Some(&access(&again)),
            json!({ "org": "dha" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK);

    // The console sees both, with their admins, and who's in several.
    let (status, list) = t.admin(Method::GET, "/orgs", Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{list}");
    assert_eq!(list["total"], json!(2));
    let (_, stats) = t.admin(Method::GET, "/org-stats", Value::Null).await;
    assert_eq!(stats["orgs"], json!(2));
    assert_eq!(stats["memberships"], json!(3));
    assert_eq!(stats["in_several"], json!(1));
    assert_eq!(stats["verified_domains"], json!(1));
    let (_, members) = t.admin(Method::GET, "/orgs/dha/members", Value::Null).await;
    let im = members
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["user"]["id"] == json!(imran_id))
        .unwrap();
    assert_eq!(im["other_orgs"], json!(["gulberg-residency"]));
    // A role people hold can't go; nor the creator or default role.
    let (status, _) = t.admin(Method::DELETE, "/roles/admin", Value::Null).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = t.admin(Method::DELETE, "/roles/guard", Value::Null).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "nobody holds it now");
    // The console's metadata is private to it and the backend.
    let (status, o) = t
        .admin(
            Method::PATCH,
            "/orgs/dha",
            json!({ "private_metadata": { "plan": "city" }, "public_metadata": { "tier": 2 } }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{o}");
    let (_, seen) = t.app(Method::GET, "/orgs/dha", Some(&i), Value::Null).await;
    assert_eq!(seen["public_metadata"], json!({ "tier": 2 }));
    assert!(seen.get("private_metadata").is_none());

    // The backend's grant with an org is a membership (the organization made if new).
    backend::grant(
        &t.state,
        "sac",
        Grant {
            email: "sara@example.com".into(),
            name: None,
            org: Some("model-town".into()),
            role: Some("resident".into()),
        },
        "backend:sac",
    )
    .await
    .unwrap();
    let (_, sara_orgs) = t
        .app(Method::GET, "/user/orgs", Some(&s), Value::Null)
        .await;
    let slugs: Vec<&str> = sara_orgs
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["org"]["slug"].as_str().unwrap())
        .collect();
    assert_eq!(slugs, ["dha", "model-town"]);

    // Deleting an organization takes it out of everyone's sessions.
    let (status, _) = t
        .app(Method::DELETE, "/orgs/dha", Some(&i), Value::Null)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let again = t.refresh(&again).await;
    assert_eq!(claims(&again["access_token"])["org"], Value::Null);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_required_organization_shows_in_the_token(db: PgPool) {
    let t = setup(db).await;
    let (status, _) = t
        .admin(
            Method::PUT,
            "/settings",
            settings(
                json!({ "on": true, "required": true, "allow_create": false, "noun": "team" }),
            ),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let s = t.sign_up("ali@example.com", "Ali").await;
    let c = claims(&s["access_token"]);
    assert_eq!(c["pending"], json!("choose_org"));
    let (status, e) = t
        .app(
            Method::POST,
            "/orgs",
            Some(&access(&s)),
            json!({ "name": "Ops" }),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(
        e["error"]["message"].as_str().unwrap().contains("team"),
        "{e}"
    );
    // The console makes it with an owner; the owner's next sign-in starts in it.
    let (status, o) = t
        .admin(
            Method::POST,
            "/orgs",
            json!({ "name": "Ops", "owner": s["user"]["id"] }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{o}");
    let next = t.refresh(&s).await;
    assert_eq!(
        claims(&next["access_token"])["pending"],
        json!("choose_org"),
        "this session chose nothing yet"
    );
    let (status, signed_in) = t
        .app(
            Method::POST,
            "/token",
            None,
            json!({ "grant_type": "password", "email": "ali@example.com", "password": "hunter22hunter" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let c = claims(&signed_in["access_token"]);
    assert_eq!(c["org"], json!("ops"));
    assert!(c.get("pending").is_none());
}

/// Someone signed up with Imran's address before he was invited. The emailed invitation shows
/// the address is his, so their password goes and the one he picks counts.
#[sqlx::test(migrator = "MIGRATOR")]
async fn an_invitation_takes_an_address_back_from_a_stranger(db: PgPool) {
    let t = setup(db.clone()).await;
    let (status, s) = t
        .admin(Method::PUT, "/settings", settings(json!({ "on": true })))
        .await;
    assert_eq!(status, StatusCode::OK, "{s}");
    let stranger = t.sign_up("imran@example.com", "Someone").await;
    let ayesha = t.sign_up("ayesha@example.com", "Ayesha").await;
    let a = access(&ayesha);
    let (status, org) = t
        .app(
            Method::POST,
            "/orgs",
            Some(&a),
            json!({ "name": "Gulberg Residency" }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{org}");
    let (status, inv) = t
        .app(
            Method::POST,
            "/orgs/gulberg-residency/invitations",
            Some(&a),
            json!({ "email": "imran@example.com" }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{inv}");
    let link = t.last(Kind::OrgInvite).link.unwrap();
    let (status, joined) = t
        .app(
            Method::POST,
            "/invitations/accept",
            None,
            json!({ "token": token_of(&link), "password": "imrans-own-password" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{joined}");

    for (password, expected) in [
        ("hunter22hunter", StatusCode::UNPROCESSABLE_ENTITY),
        ("imrans-own-password", StatusCode::OK),
    ] {
        let (status, r) = t
            .app(
                Method::POST,
                "/token",
                None,
                json!({ "grant_type": "password", "email": "imran@example.com", "password": password }),
            )
            .await;
        assert_eq!(status, expected, "{password}: {r}");
    }
    let (status, _) = t
        .app(Method::GET, "/user", Some(&access(&stranger)), Value::Null)
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "their session ended");
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_change_to_what_a_role_may_do_can_be_undone(db: PgPool) {
    let t = setup(db.clone()).await;
    let (status, s) = t
        .admin(Method::PUT, "/settings", settings(json!({ "on": true })))
        .await;
    assert_eq!(status, StatusCode::OK, "{s}");
    for key in ["gates:open", "visits:read"] {
        let (status, p) = t
            .admin(Method::POST, "/permissions", json!({ "key": key }))
            .await;
        assert_eq!(status, StatusCode::CREATED, "{p}");
    }
    let (status, r) = t
        .admin(
            Method::POST,
            "/roles",
            json!({ "key": "guard", "name": "Guard", "permissions": ["gates:open"] }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{r}");
    let guard = async || {
        let (_, v) = t.admin(Method::GET, "/roles", Value::Null).await;
        v["roles"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["key"] == json!("guard"))
            .map(|r| r["permissions"].clone())
            .unwrap()
    };
    let changes = async || {
        let (status, v) = t.admin(Method::GET, "/role-changes", Value::Null).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        v.as_array().unwrap().clone()
    };
    let undo = async |c: &Value| {
        let path = format!("/role-changes/{}/undo", c["id"].as_str().unwrap());
        t.admin(Method::POST, &path, Value::Null).await
    };
    // Making a role takes nothing from anyone; nor does saving it as it is.
    let save = async |perms: Value| {
        let (status, v) = t
            .admin(
                Method::PATCH,
                "/roles/guard",
                json!({ "permissions": perms }),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{v}");
    };
    save(json!(["gates:open"])).await;
    assert!(changes().await.is_empty());

    // Someone who holds it, then the wrong tick.
    let session = t.sign_up("bilal@example.com", "Bilal").await;
    let (status, org) = t
        .app(
            Method::POST,
            "/orgs",
            Some(&access(&session)),
            json!({ "name": "Gate Co" }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{org}");
    sqlx::query(
        "INSERT INTO auth.users (id, project_id, email, name, created_by)
         SELECT gen_random_uuid(), project_id, 'sana@example.com', 'Sana', created_by FROM auth.users",
    )
    .execute(&db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO auth.memberships (org_id, user_id, project_id, role, joined_by)
         SELECT o.id, u.id, u.project_id, 'guard', m.joined_by
           FROM auth.orgs o, auth.users u, auth.memberships m WHERE u.name = 'Sana'",
    )
    .execute(&db)
    .await
    .unwrap();
    save(json!(["visits:read"])).await;
    let c = changes().await;
    assert_eq!(c.len(), 1);
    assert_eq!(
        c[0]["roles"],
        json!([{ "role": "guard", "gained": ["visits:read"], "lost": ["gates:open"], "people": 1, "orgs": 1 }])
    );
    assert!(!c[0]["actor"].as_str().unwrap().is_empty());

    // What came after it stays.
    save(json!(["visits:read", "sys:members:read"])).await;
    let (status, v) = undo(&c[0]).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(guard().await, json!(["gates:open", "sys:members:read"]));
    let (status, _) = undo(&c[0]).await;
    assert_eq!(status, StatusCode::CONFLICT, "once is enough");
    // Undoing the undo does it again.
    let c = changes().await;
    assert_eq!(c.len(), 3);
    assert_eq!(c[0]["undo_of"], c[2]["id"]);
    assert_eq!(c[2]["undone"], json!(true));
    let (status, _) = undo(&c[0]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(guard().await, json!(["sys:members:read", "visits:read"]));

    // A deleted permission comes back, to the roles that had it.
    let (status, _) = t
        .admin(Method::DELETE, "/permissions/visits:read", Value::Null)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(guard().await, json!(["sys:members:read"]));
    let c = changes().await;
    assert_eq!(c[0]["permission"], json!("visits:read"));
    let (status, v) = undo(&c[0]).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(guard().await, json!(["sys:members:read", "visits:read"]));
    // Several roles are one change, and all or nothing.
    let before = changes().await.len();
    let (status, _) = t
        .admin(
            Method::POST,
            "/role-changes",
            json!({ "roles": { "guard": [], "nobody": ["gates:open"] } }),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(guard().await, json!(["sys:members:read", "visits:read"]));
    let both = json!({ "roles": { "guard": ["gates:open"], "member": ["visits:read"] } });
    let (status, v) = t.admin(Method::POST, "/role-changes", both.clone()).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let c = changes().await;
    assert_eq!(c.len(), before + 1);
    assert_eq!(c[0]["id"], v["id"]);
    assert_eq!(c[0]["roles"].as_array().unwrap().len(), 2);
    let (status, v) = t.admin(Method::POST, "/role-changes", both).await;
    assert_eq!(
        (status, v),
        (StatusCode::OK, Value::Null),
        "nothing changed"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_removed_role_hands_its_people_over(db: PgPool) {
    let t = setup(db.clone()).await;
    let (status, s) = t
        .admin(Method::PUT, "/settings", settings(json!({ "on": true })))
        .await;
    assert_eq!(status, StatusCode::OK, "{s}");
    for (key, perms) in [
        ("guard", json!([])),
        ("boss", json!(["sys:members:manage", "sys:members:read"])),
    ] {
        let (status, r) = t
            .admin(
                Method::POST,
                "/roles",
                json!({ "key": key, "name": key, "permissions": perms }),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{r}");
    }
    let session = t.sign_up("bilal@example.com", "Bilal").await;
    let (status, org) = t
        .app(
            Method::POST,
            "/orgs",
            Some(&access(&session)),
            json!({ "name": "Gate Co" }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{org}");
    let has = async |role: &str| {
        let (status, v) = t
            .admin(Method::GET, &format!("/users?org_role={role}"), Value::Null)
            .await;
        assert_eq!(status, StatusCode::OK, "{v}");
        v["total"].as_i64().unwrap()
    };
    let remove = async |path: &str| t.admin(Method::DELETE, path, Value::Null).await;
    let give = async |role: &str| {
        sqlx::query("UPDATE auth.memberships SET role = $1")
            .bind(role)
            .execute(&db)
            .await
            .unwrap();
    };

    give("guard").await;
    assert_eq!((has("guard").await, has("member").await), (1, 0));
    let (status, _) = remove("/roles/guard").await;
    assert_eq!(status, StatusCode::CONFLICT, "someone holds it");
    let (status, _) = remove("/roles/guard?move_to=guard").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, v) = remove("/roles/guard?move_to=member").await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{v}");
    assert_eq!(has("member").await, 1);

    // The only one who manages members keeps a role that can.
    give("boss").await;
    let (status, v) = remove("/roles/boss?move_to=member").await;
    assert_eq!(status, StatusCode::CONFLICT, "{v}");
    assert_eq!(has("boss").await, 1);
    let (status, v) = remove("/roles/boss?move_to=admin").await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{v}");
    assert_eq!(has("admin").await, 1);
}
