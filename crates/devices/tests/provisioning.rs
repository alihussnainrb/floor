//! Provisioning against a real Postgres (`DATABASE_URL`, see crates/core/tests/api.rs): CAs,
//! enrollment groups, quarantine, rejecting and the log.

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use floor::api::CreateProject;
use floor_core::{CoreState, MIGRATOR, SecretBox};
use floor_identity::{AdminToken, IdentityState, require_operator};
use http_body_util::BodyExt;
use p256::ecdsa::signature::Signer;
use p256::ecdsa::{Signature, SigningKey};
use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyPair};
use serde_json::{Value, json};
use sqlx::PgPool;
use time::OffsetDateTime;
use tower::ServiceExt;

const ADMIN: &str = "test-admin-token-test-admin-token-0000";
const ISSUER: &str = "http://floor.test";

fn app(db: PgPool) -> Router {
    let secrets = SecretBox::from_base64("BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=").unwrap();
    let identity = IdentityState::new(db.clone(), AdminToken::new(ADMIN), secrets.clone(), ISSUER);
    floor_core::http::router(CoreState { db, secrets })
        .nest(
            "/admin",
            floor_devices::http::admin_router(identity.clone()),
        )
        .merge(floor_devices::http::operator_router(identity.clone()))
        .layer(axum::middleware::from_fn_with_state(
            identity.clone(),
            require_operator,
        ))
        .merge(floor_devices::http::device_router(identity))
}

async fn call(
    app: &Router,
    method: Method,
    uri: &str,
    admin: bool,
    body: Value,
) -> (StatusCode, Value) {
    let mut b = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json");
    if admin {
        b = b.header("authorization", format!("Bearer {ADMIN}"));
    }
    let res = app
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

fn b64(b: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(b)
}

/// A device's public key, for rcgen to certify.
struct Pub(Vec<u8>);

impl rcgen::PublicKeyData for Pub {
    fn der_bytes(&self) -> &[u8] {
        &self.0
    }
    fn algorithm(&self) -> &'static rcgen::SignatureAlgorithm {
        &rcgen::PKCS_ECDSA_P256_SHA256
    }
}

struct Ca {
    pem: String,
    issuer: Issuer<'static, KeyPair>,
}

fn ca(name: &str) -> Ca {
    let mut p = CertificateParams::new(vec![]).unwrap();
    p.distinguished_name.push(DnType::CommonName, name);
    p.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    let key = KeyPair::generate().unwrap();
    let pem = p.self_signed(&key).unwrap().pem();
    Ca {
        pem,
        issuer: Issuer::new(p, key),
    }
}

struct Sim {
    key: SigningKey,
    hw: &'static str,
}

impl Sim {
    fn new(hw: &'static str, seed: u8) -> Self {
        Self {
            key: SigningKey::from_slice(&[seed; 32]).unwrap(),
            hw,
        }
    }

    fn sec1(&self) -> Vec<u8> {
        self.key
            .verifying_key()
            .to_sec1_point(false)
            .as_bytes()
            .to_vec()
    }

    fn jwk(&self) -> Value {
        let p = self.sec1();
        json!({ "kty": "EC", "crv": "P-256", "x": b64(&p[1..33]), "y": b64(&p[33..65]) })
    }

    fn cert(&self, ca: &Ca) -> String {
        let mut p = CertificateParams::new(vec![]).unwrap();
        p.distinguished_name.push(DnType::CommonName, self.hw);
        p.signed_by(&Pub(self.sec1()), &ca.issuer).unwrap().pem()
    }

    fn claim(&self, chain: Option<String>, code: Option<&str>) -> Value {
        json!({
            "project": "sl", "hardware_id": self.hw, "public_key": self.jwk(),
            "certificate_chain": chain, "claim_code": code
        })
    }

    fn token_body(&self) -> Value {
        let now = OffsetDateTime::now_utc().unix_timestamp();
        let header = b64(br#"{"alg":"ES256","typ":"JWT"}"#);
        let claims = json!({ "iss": format!("sl/{}", self.hw), "aud": format!("{ISSUER}/v1/devices/token"), "iat": now, "exp": now + 120 });
        let input = format!("{header}.{}", b64(claims.to_string().as_bytes()));
        let sig: Signature = self.key.sign(input.as_bytes());
        json!({ "assertion": format!("{input}.{}", b64(&sig.to_bytes())) })
    }
}

fn reason_of<'a>(quarantine: &'a Value, hw: &str) -> &'a str {
    quarantine
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["hardware_id"] == hw)
        .unwrap_or_else(|| panic!("{hw} isn't in quarantine: {quarantine}"))["reason"]
        .as_str()
        .unwrap()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn groups_admit_and_quarantine_holds_the_rest(db: PgPool) {
    let app = app(db.clone());
    floor_core::projects::create(
        &db,
        CreateProject {
            slug: "sl".into(),
            name: "Street Lights".into(),
            hostnames: vec![],
        },
    )
    .await
    .unwrap();
    let factory = ca("Acme Factory CA G2");
    let stranger = ca("SZL Test CA");

    // The project trusts the factory CA; a group admits one controller of batch 2611.
    let (status, added) = call(
        &app,
        Method::POST,
        "/projects/sl/certificate-authorities",
        true,
        json!({ "name": "Factory CA G2", "certificate": factory.pem }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{added}");
    assert_eq!(added["state"], "trusted");
    let ca_id = added["id"].as_str().unwrap().to_owned();
    let (status, again) = call(
        &app,
        Method::POST,
        "/projects/sl/certificate-authorities",
        true,
        json!({ "name": "Twice", "certificate": factory.pem }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{again}");

    let (status, group) = call(
        &app,
        Method::POST,
        "/projects/sl/enrollment-groups",
        true,
        json!({ "name": "Batch 2611", "method": "certificate", "ca_id": ca_id,
                "hardware_prefix": "INL-C3-2611-", "slots": 1 }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{group}");
    let group_id = group["id"].as_str().unwrap().to_owned();

    // In the batch, with a slot: in at once, and it gets tokens.
    let first = Sim::new("INL-C3-2611-0001", 11);
    let (status, body) = call(
        &app,
        Method::POST,
        "/devices/claim",
        false,
        first.claim(Some(first.cert(&factory)), None),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "active");
    assert_eq!(body["group"], "Batch 2611");
    let (status, _) = call(
        &app,
        Method::POST,
        "/devices/token",
        false,
        first.token_body(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // Someone else's key under that certificate is refused outright.
    let thief = Sim::new("INL-C3-2611-0001", 12);
    let mut stolen = thief.claim(None, None);
    stolen["certificate_chain"] = json!(first.cert(&factory));
    let (status, _) = call(&app, Method::POST, "/devices/claim", false, stolen).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // The group is full; another batch has no group; a stranger's CA isn't trusted; no proof.
    let second = Sim::new("INL-C3-2611-0002", 13);
    let december = Sim::new("INL-C3-2612-0031", 14);
    let szl = Sim::new("SZL-8812-77A1", 15);
    let bare = Sim::new("SL-GW-0007", 16);
    for (sim, chain) in [
        (&second, Some(second.cert(&factory))),
        (&december, Some(december.cert(&factory))),
        (&szl, Some(szl.cert(&stranger))),
        (&bare, None),
    ] {
        let (status, body) = call(
            &app,
            Method::POST,
            "/devices/claim",
            false,
            sim.claim(chain, None),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["status"], "pending", "{}", sim.hw);
    }
    // Asking again counts, and doesn't fill the log.
    call(
        &app,
        Method::POST,
        "/devices/claim",
        false,
        szl.claim(Some(szl.cert(&stranger)), None),
    )
    .await;

    let (_, q) = call(
        &app,
        Method::GET,
        "/projects/sl/quarantine",
        true,
        Value::Null,
    )
    .await;
    assert_eq!(q.as_array().unwrap().len(), 4, "{q}");
    assert!(reason_of(&q, second.hw).contains("full"), "{q}");
    assert!(
        reason_of(&q, december.hw).contains("no enrollment group takes"),
        "{q}"
    );
    assert!(reason_of(&q, szl.hw).contains("SZL Test CA"), "{q}");
    assert!(reason_of(&q, bare.hw).contains("No certificate"), "{q}");
    let szl_row = q
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["hardware_id"] == szl.hw)
        .unwrap();
    assert_eq!(szl_row["attempts"], 2);
    assert!(
        szl_row["cert_issuer"]
            .as_str()
            .unwrap()
            .contains("SZL Test CA")
    );
    let dec_row = q
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["hardware_id"] == december.hw)
        .unwrap();
    assert_eq!(dec_row["ca_name"], "Factory CA G2");

    // An operator lets the December unit in, into the group; rejects the stranger.
    let id_of = |hw: &str| {
        q.as_array()
            .unwrap()
            .iter()
            .find(|d| d["hardware_id"] == hw)
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let (status, body) = call(
        &app,
        Method::POST,
        &format!("/admin/devices/{}/admit", id_of(december.hw)),
        true,
        json!({ "group_id": group_id }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "active");
    let (status, body) = call(
        &app,
        Method::POST,
        &format!("/admin/devices/{}/reject", id_of(szl.hw)),
        true,
        json!({ "reason": "A supplier's test unit" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "revoked");
    // Its key and certificate are blocked now.
    let (status, body) = call(
        &app,
        Method::POST,
        "/devices/claim",
        false,
        szl.claim(Some(szl.cert(&stranger)), None),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    let (status, _) = call(
        &app,
        Method::POST,
        &format!("/admin/devices/{}/reject", id_of(december.hw)),
        true,
        Value::Null,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "only quarantined devices are rejected"
    );

    // A claim-code group: its codes let devices in without anyone approving.
    let (status, codes_group) = call(
        &app,
        Method::POST,
        "/projects/sl/enrollment-groups",
        true,
        json!({ "name": "Gateways", "method": "claim_code" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{codes_group}");
    let (status, created) = call(
        &app,
        Method::POST,
        "/projects/sl/claim-codes",
        true,
        json!({ "count": 2, "group_id": codes_group["id"] }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let code = created["codes"][0].as_str().unwrap().to_owned();
    let gw = Sim::new("GW-39", 17);
    let (_, body) = call(
        &app,
        Method::POST,
        "/devices/claim",
        false,
        gw.claim(None, Some(&code)),
    )
    .await;
    assert_eq!(body["status"], "active", "{body}");
    assert_eq!(body["group"], "Gateways");

    let (_, groups) = call(
        &app,
        Method::GET,
        "/projects/sl/enrollment-groups",
        true,
        Value::Null,
    )
    .await;
    let by_name = |n: &str| {
        groups
            .as_array()
            .unwrap()
            .iter()
            .find(|g| g["name"] == n)
            .unwrap()
            .clone()
    };
    assert_eq!(by_name("Batch 2611")["used"], 2);
    assert_eq!(by_name("Batch 2611")["ca_name"], "Factory CA G2");
    assert_eq!(by_name("Gateways")["used"], 1);
    assert_eq!(by_name("Gateways")["codes_unused"], 1);

    // A group's CA can't go while the group needs it; blocking it refuses its devices.
    let (status, _) = call(
        &app,
        Method::DELETE,
        &format!("/projects/sl/certificate-authorities/{ca_id}"),
        true,
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, cas) = call(
        &app,
        Method::GET,
        "/projects/sl/certificate-authorities",
        true,
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(cas[0]["devices"], 3, "{cas}");
    let (status, _) = call(
        &app,
        Method::PATCH,
        &format!("/projects/sl/certificate-authorities/{ca_id}"),
        true,
        json!({ "state": "blocked" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let late = Sim::new("INL-C3-2611-0009", 18);
    let (status, _) = call(
        &app,
        Method::POST,
        "/devices/claim",
        false,
        late.claim(Some(late.cert(&factory)), None),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // The log has it all, newest first.
    let (_, log) = call(
        &app,
        Method::GET,
        "/projects/sl/enrollments",
        true,
        Value::Null,
    )
    .await;
    let outcomes: Vec<&str> = log
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["outcome"].as_str().unwrap())
        .collect();
    assert_eq!(outcomes[0], "refused", "{log}");
    for o in ["enrolled", "quarantined", "approved", "rejected", "refused"] {
        assert!(outcomes.contains(&o), "{o} missing: {log}");
    }
    let quarantined = outcomes.iter().filter(|o| **o == "quarantined").count();
    assert_eq!(quarantined, 4, "a repeated claim isn't logged again");
}
