//! The gateway end to end against a real Postgres (`DATABASE_URL`, see crates/core/tests/api.rs):
//! real HTTP, HTTPS and MQTTS listeners with self-signed certificates, a local upstream that
//! echoes what it received, and a TCP echo server standing in for the MQTT broker.

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicUsize, Ordering::SeqCst};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use floor::api::CreateProject;
use floor_core::{MIGRATOR, SecretBox};
use floor_gateway::{GatewayConfig, GatewayState};
use floor_identity::{AdminToken, IdentityState, require_operator};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tower::ServiceExt;

const ADMIN: &str = "test-admin-token-test-admin-token-0000";
const KEY: &str = "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=";

fn api(db: PgPool, gw: GatewayState) -> Router {
    let secrets = SecretBox::from_base64(KEY).unwrap();
    let identity = IdentityState::new(db, AdminToken::new(ADMIN), secrets, "http://floor.test");
    let v1 = Router::new()
        .nest("/admin", floor_gateway::http::admin_router(gw))
        .layer(axum::middleware::from_fn_with_state(
            identity,
            require_operator,
        ));
    Router::new().nest("/v1", v1)
}

async fn call(app: &Router, method: Method, uri: &str, body: Value) -> (StatusCode, Value) {
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {ADMIN}"))
        .body(Body::from(body.to_string()))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// A port for the gateway to listen on. It's let go of here and bound again later, so it's none
/// that a test running beside this one gets from `127.0.0.1:0`: systems hand those out from
/// 32768 up.
fn free_port() -> SocketAddr {
    static NEXT: AtomicU16 = AtomicU16::new(21000);
    loop {
        let addr = SocketAddr::from(([127, 0, 0, 1], NEXT.fetch_add(1, SeqCst)));
        assert!(addr.port() < 32768, "no free port");
        if std::net::TcpListener::bind(addr).is_ok() {
            return addr;
        }
    }
}

/// An upstream that answers with the path and headers it got.
async fn upstream() -> String {
    async fn echo(req: Request<Body>) -> axum::Json<Value> {
        let headers: &HeaderMap = req.headers();
        let h = |n: &str| {
            headers
                .get(n)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned)
        };
        axum::Json(json!({
            "path": req.uri().path_and_query().map(|p| p.as_str()),
            "host": h("host"),
            "xff": h("x-forwarded-for"),
            "proto": h("x-forwarded-proto"),
            "real_ip": h("x-real-ip"),
            "request_id": h("x-request-id"),
            "secret": h("x-secret"),
            "floor_org": h("x-floor-org"),
        }))
    }
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        axum::serve(listener, Router::new().fallback(echo))
            .await
            .unwrap()
    });
    url
}

/// A "MediaMTX" that says so, with the path it got.
async fn mediamtx() -> String {
    async fn answer(req: Request<Body>) -> String {
        format!("mediamtx {}", req.uri().path())
    }
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        axum::serve(listener, Router::new().fallback(answer))
            .await
            .unwrap()
    });
    url
}

/// A "broker" that echoes bytes back.
async fn tcp_echo() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    tokio::spawn(async move {
        loop {
            let (mut s, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let mut buf = [0u8; 1024];
                while let Ok(n) = s.read(&mut buf).await {
                    if n == 0 || s.write_all(&buf[..n]).await.is_err() {
                        break;
                    }
                }
            });
        }
    });
    addr
}

struct Ports {
    http: SocketAddr,
    https: SocketAddr,
    mqtts: SocketAddr,
}

fn client(ports: &Ports) -> reqwest::Client {
    let mut b = reqwest::Client::builder()
        .danger_accept_invalid_certs(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10));
    for host in [
        "sl.test",
        "floor.test",
        "old.test",
        "mqtt.test",
        "nowhere.test",
    ] {
        b = b.resolve(host, ports.https).resolve(host, ports.http);
    }
    b.build().unwrap()
}

async fn wait_for_certs(app: &Router, n: usize) {
    for _ in 0..100 {
        let (_, certs) = call(
            app,
            Method::GET,
            "/v1/admin/domains/certificates",
            Value::Null,
        )
        .await;
        let active = certs
            .as_array()
            .map(|a| a.iter().filter(|c| c["status"] == "active").count())
            .unwrap_or(0);
        if active >= n {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("certificates were not issued");
}

/// The gateway listens a moment after its workers start, which may have the certificates first.
async fn wait_for_ports(ports: &Ports) {
    for addr in [ports.http, ports.https, ports.mqtts] {
        for _ in 0..100 {
            if tokio::net::TcpStream::connect(addr).await.is_ok() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn routes_tls_limits_and_mqtts(db: PgPool) {
    floor_core::projects::create(
        &db,
        CreateProject {
            slug: "sl".into(),
            name: "Street Lights".into(),
            hostnames: vec!["sl.test".into(), "old.test".into()],
        },
    )
    .await
    .unwrap();
    let up = upstream().await;
    let broker = tcp_echo().await;
    let ports = Ports {
        http: free_port(),
        https: free_port(),
        mqtts: free_port(),
    };
    let mut config = GatewayConfig::off(up.clone());
    config.http = Some(ports.http);
    config.https = Some(ports.https);
    config.mqtts = Some(ports.mqtts);
    config.server_hostname = Some("floor.test".into());
    config.mqtt_upstream = Some(broker);
    config.media_upstream = Some(mediamtx().await);
    config.upstream_timeout = Duration::from_secs(5);
    let gw = GatewayState::new(db.clone(), SecretBox::from_base64(KEY).unwrap(), config).unwrap();
    let app = api(db.clone(), gw.clone());

    // Validation.
    let (status, body) = call(
        &app,
        Method::POST,
        "/v1/admin/domains/routes",
        json!({"hostname": "sl.test", "kind": "upstream", "upstreams": [up]}),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("belongs to sl")
    );
    let (status, _) = call(
        &app,
        Method::POST,
        "/v1/admin/domains/routes",
        json!({"hostname": "other.test", "project": "sl", "kind": "upstream", "upstreams": [up]}),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // sl.test → the upstream, /api limited to 2 a minute and stripped.
    let (status, route) = call(
        &app,
        Method::POST,
        "/v1/admin/domains/routes",
        json!({"hostname": "sl.test", "project": "sl", "kind": "upstream", "upstreams": [up]}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{route}");
    let (status, _) = call(
        &app,
        Method::POST,
        "/v1/admin/domains/routes",
        json!({"hostname": "sl.test", "path_prefix": "/api", "project": "sl", "kind": "upstream",
               "upstreams": [up], "strip_prefix": true, "rate_limit": 2}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _) = call(
        &app,
        Method::POST,
        "/v1/admin/domains/routes",
        json!({"hostname": "sl.test", "path_prefix": "/api", "project": "sl", "kind": "upstream",
               "upstreams": [up]}),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    // old.test redirects; floor.test is floord itself (here: the same echo server); mqtt.test.
    for body in [
        json!({"hostname": "old.test", "project": "sl", "kind": "redirect",
               "redirect_to": "https://sl.test/"}),
        json!({"hostname": "floor.test", "kind": "floor"}),
        json!({"hostname": "mqtt.test", "kind": "mqtt"}),
    ] {
        let (status, r) = call(&app, Method::POST, "/v1/admin/domains/routes", body).await;
        assert_eq!(status, StatusCode::CREATED, "{r}");
    }

    let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
    gw.spawn_workers();
    let server = tokio::spawn(gw.clone().serve(stop_rx));
    wait_for_certs(&app, 4).await;
    wait_for_ports(&ports).await;
    let (_, certs) = call(
        &app,
        Method::GET,
        "/v1/admin/domains/certificates",
        Value::Null,
    )
    .await;
    assert_eq!(certs[0]["issuer"], "self-signed (development)");

    let c = client(&ports);
    let https = |host: &str, path: &str| format!("https://{host}:{}{path}", ports.https.port());
    let http = |host: &str, path: &str| format!("http://{host}:{}{path}", ports.http.port());

    // Proxied over HTTPS (HTTP/2 through ALPN), with forwarding headers; spoofed ones replaced.
    let res = c
        .get(https("sl.test", "/hello?x=1"))
        .header("x-forwarded-for", "6.6.6.6")
        .header("x-secret", "kept")
        .header("x-floor-org", "somebody-elses")
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.version(), reqwest::Version::HTTP_2);
    let rid = res.headers()["x-request-id"].to_str().unwrap().to_owned();
    let seen: Value = res.json().await.unwrap();
    assert_eq!(seen["path"], "/hello?x=1");
    assert_eq!(seen["proto"], "https");
    assert_eq!(seen["xff"], "127.0.0.1");
    assert_eq!(seen["real_ip"], "127.0.0.1");
    assert_eq!(seen["secret"], "kept");
    assert_eq!(seen["floor_org"], Value::Null);
    assert_eq!(seen["request_id"], rid.as_str());
    assert!(seen["host"].as_str().unwrap().starts_with("sl.test"));

    // Floor's own side of an app isn't on the internet, however it's asked for; its health is.
    for (path, status) in [
        ("/_floor/events/mqtt.events", StatusCode::NOT_FOUND),
        ("//%5ffloor/events/mqtt.events", StatusCode::NOT_FOUND),
        ("/_floor/health", StatusCode::OK),
    ] {
        let r = c.post(https("sl.test", path)).send().await.unwrap();
        assert_eq!(r.status(), status, "{path}");
    }

    // Prefix stripped; then the rate limit.
    let seen: Value = c
        .get(https("sl.test", "/api/v1/x"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(seen["path"], "/v1/x");
    assert_eq!(
        c.get(https("sl.test", "/api"))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    let limited = c.get(https("sl.test", "/api")).send().await.unwrap();
    assert_eq!(limited.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(limited.headers().contains_key("retry-after"));
    // Other paths aren't limited.
    assert_eq!(
        c.get(https("sl.test", "/x")).send().await.unwrap().status(),
        StatusCode::OK
    );

    // HTTP redirects to HTTPS; challenge paths answer even without a token.
    let res = c.get(http("sl.test", "/a?b=c")).send().await.unwrap();
    assert_eq!(res.status(), StatusCode::PERMANENT_REDIRECT);
    assert_eq!(
        res.headers()["location"],
        format!("https://sl.test:{}/a?b=c", ports.https.port()).as_str()
    );
    let res = c
        .get(http("sl.test", "/.well-known/acme-challenge/nope"))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);

    // Redirect routes, floor routes, unknown hosts, MQTT hosts over HTTP.
    let res = c.get(https("old.test", "/x?y=1")).send().await.unwrap();
    assert_eq!(res.status(), StatusCode::PERMANENT_REDIRECT);
    assert_eq!(res.headers()["location"], "https://sl.test/x?y=1");
    assert_eq!(
        c.get(https("floor.test", "/v1/x"))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    // On Floor's own hostname, WebRTC (WHEP, WHIP and their sessions) goes to MediaMTX, so a
    // product's site can play `whep_base` = floord's public URL.
    for path in ["/sl/gate-1/whep", "/sl/gate-1/whip", "/sl/gate-1/whep/abc"] {
        let res = c.post(https("floor.test", path)).send().await.unwrap();
        assert_eq!(res.text().await.unwrap(), format!("mediamtx {path}"));
    }
    let res = c
        .post(https("floor.test", "/v1/sl/whep"))
        .send()
        .await
        .unwrap();
    assert!(!res.text().await.unwrap().starts_with("mediamtx"));
    assert!(
        c.get(https("nowhere.test", "/")).send().await.is_err(),
        "no certificate, no TLS"
    );
    assert_eq!(
        c.get(http("nowhere.test", "/"))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        c.get(https("mqtt.test", "/"))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );

    // An upstream that's down: 502, and the health check notices.
    let dead = format!("http://{}", free_port());
    let id = route["id"].as_str().unwrap();
    let (status, _) = call(
        &app,
        Method::PATCH,
        &format!("/v1/admin/domains/routes/{id}"),
        json!({"upstreams": [dead]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        c.get(https("sl.test", "/")).send().await.unwrap().status(),
        StatusCode::BAD_GATEWAY
    );
    let (_, r) = call(
        &app,
        Method::GET,
        &format!("/v1/admin/domains/routes/{id}"),
        Value::Null,
    )
    .await;
    assert_eq!(r["healthy"], json!([]));

    // MQTTS: TLS for mqtt.test and for floord's own hostname reaches the broker; another
    // hostname's TLS is cut.
    let chain: String = sqlx::query_scalar(
        "SELECT chain_pem FROM gateway.certificates WHERE hostname = 'mqtt.test'",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    let echoed = mqtts(ports.mqtts, "mqtt.test", &chain).await.unwrap();
    // A PROXY v2 header first (on by default: 16 bytes and two IPv4 addresses with ports), so
    // the broker learns the device's address and the hostname it called, then the device's own
    // bytes.
    assert!(
        echoed.starts_with(b"\r\n\r\n\0\r\nQUIT\n\x21\x11"),
        "{echoed:?}"
    );
    assert_eq!(&echoed[28..], b"\x02\x00\x09mqtt.test\x10\x0cMQTT-ish");
    let sl_chain: String =
        sqlx::query_scalar("SELECT chain_pem FROM gateway.certificates WHERE hostname = 'sl.test'")
            .fetch_one(&db)
            .await
            .unwrap();
    assert!(mqtts(ports.mqtts, "sl.test", &sl_chain).await.is_err());
    let floor_chain: String = sqlx::query_scalar(
        "SELECT chain_pem FROM gateway.certificates WHERE hostname = 'floor.test'",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    mqtts(ports.mqtts, "floor.test", &floor_chain)
        .await
        .unwrap();

    // The access log and overview.
    let (_, recent) = call(
        &app,
        Method::GET,
        "/v1/admin/domains/requests?host=sl.test",
        Value::Null,
    )
    .await;
    let recent = recent.as_array().unwrap();
    assert!(recent.iter().any(|r| r["status"] == 429));
    assert!(
        recent
            .iter()
            .any(|r| r["request_id"] == rid.as_str() && r["bytes_out"].as_u64().unwrap() > 0)
    );
    let (_, errors) = call(
        &app,
        Method::GET,
        "/v1/admin/domains/requests?errors=true",
        Value::Null,
    )
    .await;
    assert!(
        errors
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["status"].as_u64().unwrap() >= 400)
    );
    let (_, overview) = call(&app, Method::GET, "/v1/admin/domains", Value::Null).await;
    assert_eq!(overview["routes"], 5);
    assert_eq!(overview["certificates_active"], 4);
    assert_eq!(overview["certificates"], "self_signed");

    // A hostname leaving the project takes its routes out of service.
    floor_core::projects::update(
        &db,
        "sl",
        floor::api::UpdateProject {
            hostnames: Some(vec!["sl.test".into()]),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    gw.reload().await.unwrap();
    let (_, routes) = call(
        &app,
        Method::GET,
        "/v1/admin/domains/routes?project=sl",
        Value::Null,
    )
    .await;
    let old = routes
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["hostname"] == "old.test")
        .unwrap();
    assert!(old["problem"].as_str().unwrap().contains("no longer"));
    assert_eq!(
        c.get(https("old.test", "/")).send().await.unwrap().status(),
        StatusCode::NOT_FOUND
    );

    // Shutdown writes the minute totals.
    stop_tx.send(true).unwrap();
    tokio::time::timeout(Duration::from_secs(10), server)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let requests: i64 =
        sqlx::query_scalar("SELECT coalesce(sum(requests), 0)::bigint FROM gateway.traffic")
            .fetch_one(&db)
            .await
            .unwrap();
    assert!(requests >= 8, "{requests}");
    let (_, series) = call(
        &app,
        Method::GET,
        "/v1/admin/domains/traffic?hours=1",
        Value::Null,
    )
    .await;
    assert!(!series.as_array().unwrap().is_empty());
}

/// Connect over TLS (trusting `chain`) with `sni`, send a few bytes, read the echo.
async fn mqtts(addr: SocketAddr, sni: &str, chain: &str) -> anyhow::Result<Vec<u8>> {
    use rustls::pki_types::pem::PemObject;
    use rustls::pki_types::{CertificateDer, ServerName};
    let mut roots = rustls::RootCertStore::empty();
    for c in CertificateDer::pem_slice_iter(chain.as_bytes()) {
        roots.add(c?)?;
    }
    let cfg = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()?
    .with_root_certificates(roots)
    .with_no_client_auth();
    let tcp = tokio::net::TcpStream::connect(addr).await?;
    let mut tls = tokio_rustls::TlsConnector::from(Arc::new(cfg))
        .connect(ServerName::try_from(sni.to_owned())?, tcp)
        .await?;
    tls.write_all(b"\x10\x0cMQTT-ish").await?;
    // The PROXY header (28 bytes for IPv4, then the hostname's field) and the 10 echoed.
    let mut buf = vec![0u8; 28 + 3 + sni.len() + 10];
    tokio::time::timeout(Duration::from_secs(3), tls.read_exact(&mut buf)).await??;
    Ok(buf)
}

/// Another app listens on the port of one that sleeps or restarts: it gets no request at all.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_port_taken_by_another_app_gets_nothing(db: PgPool) {
    let project = CreateProject {
        slug: "sl".into(),
        name: "Street Lights".into(),
        hostnames: vec!["sl.test".into()],
    };
    floor_core::projects::create(&db, project).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let received = Arc::new(AtomicUsize::new(0));
    let count = received.clone();
    let answer = move || async move { format!("{} requests", count.fetch_add(1, SeqCst) + 1) };
    tokio::spawn(async move { axum::serve(listener, Router::new().fallback(answer)).await });

    let http = free_port();
    let mut config = GatewayConfig::off("http://127.0.0.1:1".into());
    config.http = Some(http);
    config.redirect_http = false;
    let gw = GatewayState::new(db.clone(), SecretBox::from_base64(KEY).unwrap(), config).unwrap();
    let right = Arc::new(AtomicBool::new(false));
    let asked = Arc::new(AtomicUsize::new(0));
    let (is_right, questions) = (right.clone(), asked.clone());
    gw.set_port_check(Arc::new(move |p| {
        assert_eq!(p, port);
        questions.fetch_add(1, SeqCst);
        let ok = is_right.load(SeqCst);
        Some(Box::pin(async move {
            ok.then_some(()).ok_or_else(|| "another app's".to_owned())
        }))
    }));
    let app = api(db, gw.clone());
    let route = json!({"hostname": "sl.test", "project": "sl", "kind": "upstream",
                       "upstreams": [format!("http://127.0.0.1:{port}")]});
    let (status, body) = call(&app, Method::POST, "/v1/admin/domains/routes", route).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let (stop, stopped) = tokio::sync::watch::channel(false);
    let server = tokio::spawn(gw.serve(stopped));

    let get = || async {
        let url = format!("http://{http}/");
        let c = reqwest::Client::new();
        for _ in 0..50 {
            match c.get(&url).header("host", "sl.test").send().await {
                Ok(r) => return (r.status(), r.text().await.unwrap()),
                Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
            }
        }
        panic!("the gateway didn't start");
    };
    assert_eq!(get().await.0, StatusCode::BAD_GATEWAY);
    assert_eq!(received.load(SeqCst), 0);

    right.store(true, SeqCst);
    assert_eq!(get().await, (StatusCode::OK, "1 requests".into()));
    let before = asked.load(SeqCst);
    // The connection stays open, so there's nothing to ask again.
    assert_eq!(get().await, (StatusCode::OK, "2 requests".into()));
    assert_eq!(asked.load(SeqCst), before);

    stop.send(true).unwrap();
    server.await.unwrap().unwrap();
}

/// A project that only has devices, with nothing deployed: its address has a certificate, and
/// what Floor answers for devices gets there on both ports. Nothing else does.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_project_with_devices_or_users_and_no_deploy(db: PgPool) {
    for slug in ["sl", "web"] {
        floor_core::projects::create(
            &db,
            CreateProject {
                slug: slug.into(),
                name: slug.into(),
                hostnames: vec![format!("{slug}.apps.test")],
            },
        )
        .await
        .unwrap();
    }
    let ports = Ports {
        http: free_port(),
        https: free_port(),
        mqtts: free_port(),
    };
    let mut config = GatewayConfig::off(upstream().await);
    config.http = Some(ports.http);
    config.https = Some(ports.https);
    config.mqtts = Some(ports.mqtts);
    config.server_hostname = Some("floor.test".into());
    config.mqtt_upstream = Some(tcp_echo().await);
    config.projects_domain = Some(
        floor_core::ProjectsDomain::new("apps.test", Some("floor.test"), None, false).unwrap(),
    );
    let gw = GatewayState::new(db.clone(), SecretBox::from_base64(KEY).unwrap(), config).unwrap();
    let app = api(db.clone(), gw.clone());
    gw.spawn_workers();
    let (stop, stopped) = tokio::sync::watch::channel(false);
    let server = tokio::spawn(gw.clone().serve(stopped));

    // No devices yet, so no certificate: Let's Encrypt limits how many a domain gets.
    let certificates = async || {
        let uri = "/v1/admin/domains/certificates";
        let (_, list) = call(&app, Method::GET, uri, Value::Null).await;
        let names = list.as_array().unwrap().iter();
        names
            .map(|c| c["hostname"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(certificates().await.is_empty());

    // The first claim code is enough: the device itself can't call before there's a certificate.
    sqlx::query(
        "INSERT INTO devices.claim_codes (id, project_id, code_hash, hint, created_by)
         SELECT gen_random_uuid(), id, '\\x00', 'K4…', 'test' FROM core.projects WHERE slug = 'sl'",
    )
    .execute(&db)
    .await
    .unwrap();
    gw.reload().await.unwrap();
    wait_for_certs(&app, 1).await;
    wait_for_ports(&ports).await;
    assert_eq!(certificates().await, ["sl.apps.test"]);

    let c = reqwest::Client::builder()
        .danger_accept_invalid_certs(true)
        .resolve("sl.apps.test", ports.https)
        .timeout(Duration::from_secs(10))
        .build()
        .unwrap();
    let url = |path: &str| format!("https://sl.apps.test:{}{path}", ports.https.port());
    for path in ["/v1/devices/claim", "/v1/devices/token"] {
        let r = c.post(url(path)).send().await.unwrap();
        assert_eq!(r.status(), StatusCode::OK, "{path}");
        let got: Value = r.json().await.unwrap();
        assert_eq!(got["path"], path);
        assert!(got["host"].as_str().unwrap().starts_with("sl.apps.test"));
    }
    for path in ["/v1/devices", "/v1/projects", "/v1/admin/devices", "/"] {
        let r = c.post(url(path)).send().await.unwrap();
        assert_eq!(r.status(), StatusCode::NOT_FOUND, "{path}");
    }

    // MQTT over TLS: the broker hears which project's address it was.
    let (_, detail) = call(
        &app,
        Method::GET,
        "/v1/admin/domains/certificates",
        Value::Null,
    )
    .await;
    assert_eq!(detail[0]["status"], "active");
    let chain: String = sqlx::query_scalar("SELECT chain_pem FROM gateway.certificates")
        .fetch_one(&db)
        .await
        .unwrap();
    let echoed = mqtts(ports.mqtts, "sl.apps.test", &chain).await.unwrap();
    let fields = b"\x02\x00\x0csl.apps.test\xe0\x00\x02sl";
    assert!(
        echoed[28..].starts_with(fields),
        "{:?}",
        String::from_utf8_lossy(&echoed)
    );
    // A project without devices isn't there.
    assert!(mqtts(ports.mqtts, "web.apps.test", &chain).await.is_err());

    // Until it's set up for its users' sign-in: then they reach Floor there, for that project.
    sqlx::query(
        "INSERT INTO auth.publishable_keys (project_id, key)
         SELECT id, 'pk_web_x' FROM core.projects WHERE slug = 'web'",
    )
    .execute(&db)
    .await
    .unwrap();
    gw.reload().await.unwrap();
    wait_for_certs(&app, 2).await;
    let c = reqwest::Client::builder()
        .danger_accept_invalid_certs(true)
        .resolve("web.apps.test", ports.https)
        .timeout(Duration::from_secs(10))
        .build()
        .unwrap();
    let url = |path: &str| format!("https://web.apps.test:{}{path}", ports.https.port());
    for (method, path, status) in [
        (Method::POST, "/auth/v1/web/token", StatusCode::OK),
        (Method::OPTIONS, "/auth/v1/web/token", StatusCode::OK),
        (Method::GET, "/v1/projects/web/realtime/sse", StatusCode::OK),
        (Method::POST, "/auth/v1/sl/token", StatusCode::NOT_FOUND),
        (
            Method::GET,
            "/v1/projects/sl/realtime/sse",
            StatusCode::NOT_FOUND,
        ),
        (
            Method::GET,
            "/v1/projects/web/devices",
            StatusCode::NOT_FOUND,
        ),
    ] {
        let r = c.request(method, url(path)).send().await.unwrap();
        assert_eq!(r.status(), status, "{path}");
    }

    stop.send(true).unwrap();
    server.await.unwrap().unwrap();
}
