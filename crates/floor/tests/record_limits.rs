//! Limits on records: `user(own)` and `"group-admin"(group)` in `permissions.rs`.

use floor::testing::TestApp;
use floor::{App, Auth, Cx, Json, Limit, Limited, Method, NoContent, Path, Result, serde_json};

mod permissions {
    floor::permissions! {
        vehicles: {
            read: [admin, guard, user(own), "group-admin"(own, group)],
            edit: [admin, user(own), "group-admin"(group)],
        },
        gates: { open: [admin, guard] };
        group = groups_of,
    }

    async fn groups_of(cx: floor::Cx) -> floor::Result<Vec<String>> {
        // An empty key never matches, not even a record without a group.
        Ok(match cx.user()?.sub.as_str() {
            "sana" => vec!["north".into(), String::new()],
            _ => vec![],
        })
    }
}

struct Vehicle {
    id: i64,
    owner: &'static str,
    group: Option<&'static str>,
}

impl Limited for Vehicle {
    fn limit_key(&self, limit: &str) -> Option<String> {
        match limit {
            "own" => Some(self.owner.into()),
            "group" => Some(self.group.unwrap_or_default().into()),
            _ => None,
        }
    }
}

const VEHICLES: [Vehicle; 4] = [
    Vehicle {
        id: 1,
        owner: "imran",
        group: Some("north"),
    },
    Vehicle {
        id: 2,
        owner: "hira",
        group: Some("south"),
    },
    Vehicle {
        id: 3,
        owner: "sana",
        group: Some("south"),
    },
    Vehicle {
        id: 4,
        owner: "hira",
        group: None,
    },
];

async fn list(_cx: Cx, limit: Limit) -> Result<Json<Vec<i64>>> {
    Ok(Json(
        VEHICLES
            .iter()
            .filter(|v| limit.allows(*v))
            .map(|v| v.id)
            .collect(),
    ))
}

async fn edit(_cx: Cx, limit: Limit, Path(id): Path<i64>) -> Result<NoContent> {
    limit.check(&VEHICLES[id as usize - 1])?;
    Ok(NoContent)
}

/// What a `signed_in` route or a WebSocket asks for itself.
async fn mine(cx: Cx) -> Result<Json<serde_json::Value>> {
    let l = cx.limit("vehicles:edit").await?;
    Ok(Json(serde_json::json!({
        "all": l.all(), "own": l.keys("own"), "group": l.keys("group"),
        "can": cx.can("vehicles:edit"), "require": cx.require("vehicles:edit").is_ok(),
    })))
}

async fn open(_cx: Cx) -> Result<NoContent> {
    Ok(NoContent)
}

fn app() -> App {
    let mut app = App::new("vehicles", "0.1.0");
    app.permissions(permissions::permissions());
    app.route(
        Method::GET,
        "/api/vehicles",
        Auth::Can("vehicles:read"),
        list,
    );
    app.route(
        Method::PATCH,
        "/api/vehicles/{id}",
        Auth::Can("vehicles:edit"),
        edit,
    );
    app.route(Method::GET, "/api/mine", Auth::SignedIn, mine);
    app.route(Method::POST, "/api/open", Auth::Can("gates:open"), open);
    app
}

#[tokio::test]
async fn a_role_with_a_limit_reaches_only_its_records() {
    let t = TestApp::start(app()).await;
    let who = [
        ("admin", t.sign_in_user("ayesha", &["admin"])),
        ("guard", t.sign_in_user("bilal", &["guard"])),
        ("user", t.sign_in_user("imran", &["user"])),
        ("group-admin", t.sign_in_user("sana", &["group-admin"])),
        ("groupless", t.sign_in_user("omar", &["group-admin"])),
        ("both", t.sign_in_user("imran", &["user", "admin"])),
    ];
    let mut seen = Vec::new();
    for (name, token) in &who {
        let r = t.get("/api/vehicles", Some(token)).await;
        assert_eq!(r.status, 200, "{name}: {}", r.text());
        let mut edits = Vec::new();
        for v in &VEHICLES {
            let r = t
                .send(
                    Method::PATCH,
                    &format!("/api/vehicles/{}", v.id),
                    Some(token),
                    Some(serde_json::json!({})),
                )
                .await;
            match r.status {
                204 => edits.push(v.id),
                s => assert_eq!(s, 403, "{name}: {}", r.text()),
            }
        }
        seen.push((*name, r.json::<Vec<i64>>(), edits));
    }
    assert_eq!(
        seen,
        [
            ("admin", vec![1, 2, 3, 4], vec![1, 2, 3, 4]),
            ("guard", vec![1, 2, 3, 4], vec![]),
            ("user", vec![1], vec![1]),
            // Their own and their group's; editing, only their group's.
            ("group-admin", vec![1, 3], vec![1]),
            ("groupless", vec![], vec![]),
            // The wider role wins.
            ("both", vec![1, 2, 3, 4], vec![1, 2, 3, 4]),
        ]
    );
    // An organization's role that has it, has it in full.
    let org = t.sign_in_to_org("acme", "manager", &["vehicles:edit"]);
    let v: serde_json::Value = t.get("/api/mine", Some(&org)).await.json();
    assert_eq!(v["all"], true);
    // Nobody signed in, and a role without it.
    assert_eq!(t.get("/api/vehicles", None).await.status, 401);
    let visitor = t.sign_in(&["visitor"]);
    assert_eq!(t.get("/api/vehicles", Some(&visitor)).await.status, 403);
    assert_eq!(t.get("/api/mine", Some(&visitor)).await.status, 403);
    t.close().await;
}

#[tokio::test]
async fn a_limited_role_never_counts_as_having_it_in_full() {
    let t = TestApp::start(app()).await;
    let user = t.sign_in_user("imran", &["user"]);
    let v: serde_json::Value = t.get("/api/mine", Some(&user)).await.json();
    assert_eq!(
        v,
        serde_json::json!({ "all": false, "own": ["imran"], "group": [], "can": false, "require": false })
    );
    t.close().await;
}

#[test]
fn an_app_that_forgets_the_limit_doesnt_start() {
    assert_eq!(app().check(), Ok(()));

    // The route's permission has a limited role, and the handler doesn't take the limit.
    let mut a = app();
    a.route(
        Method::DELETE,
        "/api/vehicles/{id}",
        Auth::Can("vehicles:edit"),
        open,
    );
    let e = a.check().unwrap_err();
    assert!(
        e.contains("DELETE /api/vehicles/{id}") && e.contains("limit: Limit"),
        "{e}"
    );

    // A limit with nothing to limit.
    let mut a = app();
    a.route(Method::GET, "/api/all", Auth::SignedIn, list);
    assert!(a.check().unwrap_err().contains("needs `can"));

    // A limit permissions.rs doesn't define.
    let mut a = App::new("vehicles", "0.1.0");
    let mut p = floor::Permissions::default();
    p.allow("vehicles:read", "user", &["site"]);
    a.permissions(p);
    assert!(a.check().unwrap_err().contains("\"site\""));

    // Everyone on a channel hears everything, so it can't be limited.
    floor::channel!(Vehicles = "vehicles", String, can = "vehicles:read");
    let mut a = app();
    a.channel::<Vehicles>("Vehicles");
    assert!(a.check().unwrap_err().contains("channel"));
}

#[test]
fn an_organization_role_is_named_in_the_manifest() {
    floor::permissions! {
        gates: { open: [admin, "org:guard"], read: ["org:guard", "org:visitor"] },
    }
    let mut a = App::new("gates", "0.1.0");
    a.permissions(permissions());
    assert_eq!(a.check(), Ok(()));
    assert_eq!(
        a.describe()["permissions"],
        serde_json::json!([
            { "permission": "gates:open", "roles": ["admin"], "org_roles": ["guard"] },
            { "permission": "gates:read", "roles": [], "org_roles": ["guard", "visitor"] },
        ])
    );

    // Floor gives them their permissions, and it knows no limits.
    let mut a = App::new("gates", "0.1.0");
    let mut p = floor::Permissions::default();
    p.allow("gates:open", "org:guard", &["own"]);
    a.permissions(p);
    assert!(a.check().unwrap_err().contains("\"org:guard\""));
}

#[test]
fn the_client_and_the_manifest_know_the_limits() {
    let a = app();
    let v = a.describe();
    assert_eq!(
        v["permissions"][1],
        serde_json::json!({ "permission": "vehicles:edit", "roles": ["admin"], "limited": { "group-admin": ["group"], "user": ["own"] } })
    );
    assert_eq!(
        v["permissions"][0],
        serde_json::json!({ "permission": "gates:open", "roles": ["admin", "guard"] })
    );
    // For `limitOf` in the browser; an app without limits gets no such code.
    let ts = a.typescript();
    assert!(
        ts.contains(r#""vehicles:edit": {"group-admin":["group"],"user":["own"]},"#),
        "{ts}"
    );
    assert!(!App::new("plain", "0.1.0").typescript().contains("limitOf"));
}
