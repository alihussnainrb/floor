//! The maps API against a real Postgres with PostGIS (`DATABASE_URL`), with a small map data
//! version made here: a style, a sprite, a font, `lights.json` and a one-tile `area.pmtiles`.

use std::io::Read as _;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use floor::api::CreateProject;
use floor_core::{MIGRATOR, SecretBox};
use floor_identity::{AdminToken, IdentityState, require_operator};
use floor_maps::sprite::{Image, encode};
use floor_maps::{MapsConfig, MapsState};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

const ADMIN: &str = "test-admin-token-test-admin-token-0000";
const KEY: &str = "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=";
const HOST: &str = "maps.test";

fn write_data(dir: &Path) {
    let assets = dir.join("assets");
    std::fs::create_dir_all(assets.join("sprites/v4")).unwrap();
    std::fs::create_dir_all(assets.join("fonts/Noto Sans Regular")).unwrap();
    std::fs::write(
        assets.join("style.json"),
        r#"{"version":8,"sprite":"__BASE__/sprites/v4/light","glyphs":"__BASE__/fonts/{fontstack}/{range}.pbf",
            "sources":{"area":{"type":"vector","tiles":["__BASE__/tiles/area/{z}/{x}/{y}"]}},
            "layers":[{"id":"roads","type":"line","source":"area","source-layer":"roads",
                       "layout":{"text-font":["Noto Sans Regular"]}}]}"#,
    )
    .unwrap();
    for (suffix, ratio) in [("", 1usize), ("@2x", 2)] {
        let img = Image {
            width: 8 * ratio,
            height: 8 * ratio,
            pixels: vec![200; 64 * ratio * ratio * 4],
        };
        std::fs::write(
            assets.join(format!("sprites/v4/light{suffix}.png")),
            encode(&img).unwrap(),
        )
        .unwrap();
        std::fs::write(
            assets.join(format!("sprites/v4/light{suffix}.json")),
            format!(r#"{{"road":{{"x":0,"y":0,"width":4,"height":4,"pixelRatio":{ratio}}}}}"#),
        )
        .unwrap();
    }
    std::fs::write(assets.join("fonts/Noto Sans Regular/0-255.pbf"), b"glyphs").unwrap();
    std::fs::write(
        dir.join("area.json"),
        r#"{"version":"2026-11-01","name":"Islamabad","bbox":[72.8,33.4,73.4,33.9]}"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("lights.json"),
        json!({"lights": [
            {"id": 11, "lng": 73.0600, "lat": 33.7000, "roads": [{"names": ["Jinnah Avenue"]}]},
            {"id": 12, "lng": 73.0603, "lat": 33.7001, "roads": [{"names": ["7th Avenue"]}]},
            {"id": 20, "lng": 73.1000, "lat": 33.6500, "roads": [{"names": ["Murree Road"]}]},
        ]})
        .to_string(),
    )
    .unwrap();
    let f = std::fs::File::create(dir.join("area.pmtiles")).unwrap();
    let mut w = pmtiles::PmTilesWriter::new(pmtiles::TileType::Mvt)
        .create(f)
        .unwrap();
    w.add_tile(pmtiles::TileCoord::new(0, 0, 0).unwrap(), b"a basemap tile")
        .unwrap();
    w.finalize().unwrap();
}

struct Call {
    method: Method,
    path: String,
    key: Option<String>,
    bearer: Option<&'static str>,
    origin: Option<&'static str>,
    host: &'static str,
    body: Option<Value>,
}

fn req(method: Method, path: &str) -> Call {
    Call {
        method,
        path: path.into(),
        key: None,
        bearer: None,
        origin: None,
        host: HOST,
        body: None,
    }
}

impl Call {
    fn key(mut self, k: &str) -> Self {
        self.key = Some(k.into());
        self
    }
    fn admin(mut self) -> Self {
        self.bearer = Some(ADMIN);
        self.host = "floor.test";
        self
    }
    fn operator_on_maps(mut self) -> Self {
        self.bearer = Some(ADMIN);
        self
    }
    fn origin(mut self, o: &'static str) -> Self {
        self.origin = Some(o);
        self
    }
    fn json(mut self, v: Value) -> Self {
        self.body = Some(v);
        self
    }
    fn build(self) -> Request<Body> {
        let mut b = Request::builder()
            .method(self.method)
            .uri(self.path)
            .header(header::HOST, self.host)
            .header(header::ACCEPT_ENCODING, "gzip");
        if let Some(k) = self.key {
            b = b.header("x-inlights-key", k);
        }
        if let Some(t) = self.bearer {
            b = b.header(header::AUTHORIZATION, format!("Bearer {t}"));
        }
        if let Some(o) = self.origin {
            b = b.header(header::ORIGIN, o);
        }
        match self.body {
            Some(v) => b
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(v.to_string()))
                .unwrap(),
            None => b.body(Body::empty()).unwrap(),
        }
    }
}

async fn send(app: &Router, c: Call) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
    let res = app.clone().oneshot(c.build()).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let body = res.into_body().collect().await.unwrap().to_bytes().to_vec();
    (status, headers, body)
}

async fn call(app: &Router, c: Call) -> (StatusCode, Value) {
    let (s, _, b) = send(app, c).await;
    (s, serde_json::from_slice(&b).unwrap_or(Value::Null))
}

fn gunzip(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(b)
        .read_to_end(&mut out)
        .unwrap();
    out
}

fn tile_of(lng: f64, lat: f64, z: u32) -> (u32, u32) {
    let n = f64::from(1u32 << z);
    let x = ((lng + 180.0) / 360.0 * n).floor() as u32;
    let r = lat.to_radians();
    let y =
        ((1.0 - (r.tan() + 1.0 / r.cos()).ln() / std::f64::consts::PI) / 2.0 * n).floor() as u32;
    (x, y)
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn keys_layers_things_live_and_the_basemap(db: PgPool) {
    let data = std::env::temp_dir().join(format!("floor-maps-{}", uuid::Uuid::now_v7().simple()));
    write_data(&data);

    let slug = "trafficdemo";
    floor_core::projects::create(
        &db,
        CreateProject {
            slug: slug.into(),
            name: "Traffic".into(),
            hostnames: vec![],
        },
    )
    .await
    .unwrap();
    let secrets = SecretBox::from_base64(KEY).unwrap();
    let identity = IdentityState::new(
        db.clone(),
        AdminToken::new(ADMIN),
        secrets,
        "http://floor.test",
    );
    let hub = Arc::new(floor_realtime::hub::Hub::default());
    let maps = MapsState::new(
        db.clone(),
        identity.clone(),
        MapsConfig {
            hostnames: vec![HOST.into()],
            public_url: format!("http://{HOST}"),
            data_dir: Some(data.clone()),
            valhalla_url: None,
            ..MapsConfig::default()
        },
    )
    .with_hub(hub.clone());
    maps.start().await.unwrap();
    let app = Router::new()
        .nest(
            "/v1",
            floor_maps::admin::operator_router(maps.clone()).layer(
                axum::middleware::from_fn_with_state(identity.clone(), require_operator),
            ),
        )
        .fallback(|| async { (StatusCode::IM_A_TEAPOT, "the Floor API") })
        .layer(axum::middleware::from_fn_with_state(
            (maps.clone(), floor_maps::api::router(maps.clone())),
            floor_maps::api::serve,
        ));

    // Other hosts are not the maps API.
    let (status, _, _) = send(&app, req(Method::GET, "/v1/style.json").admin()).await;
    assert_eq!(status, StatusCode::IM_A_TEAPOT);

    // The Smart Traffic owner is the Traffic project; its keys.
    let (status, r) = call(
        &app,
        req(Method::PATCH, "/v1/maps/owners/traffic")
            .admin()
            .json(json!({"project": slug})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{r}");
    let mut secrets = std::collections::HashMap::new();
    for (name, kind, origins) in [
        ("backend", "server", json!([])),
        ("portal", "browser", json!(["https://*.inlights.ai"])),
        ("public", "public", json!(["*"])),
    ] {
        let (status, r) = call(
            &app,
            req(Method::POST, "/v1/maps/keys").admin().json(json!({
                "owner": "traffic", "name": name, "kind": kind, "origins": origins,
            })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{r}");
        secrets.insert(kind, r["secret"].as_str().unwrap().to_owned());
    }
    let (server, browser, public) = (&secrets["server"], &secrets["browser"], &secrets["public"]);

    // No key, a made-up key, a browser key from the wrong site.
    let (status, r) = call(&app, req(Method::GET, "/v1/layers")).await;
    assert_eq!(
        (status, r["error"].as_str()),
        (StatusCode::UNAUTHORIZED, Some("unknown_key"))
    );
    let (status, _) = call(
        &app,
        req(Method::GET, "/v1/layers").key("ilm_s_00000000000000000000000000000000"),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, r) = call(
        &app,
        req(Method::GET, "/v1/layers")
            .key(browser)
            .origin("https://evil.example"),
    )
    .await;
    assert_eq!(
        (status, r["error"].as_str()),
        (StatusCode::FORBIDDEN, Some("wrong_site"))
    );
    let (status, _) = call(
        &app,
        req(Method::GET, "/v1/layers")
            .key(server)
            .origin("https://x.inlights.ai"),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "a server key is not for browsers"
    );

    // Layers: only the owner's server key makes them.
    let layer = json!({"name": "Junctions", "geometry_type": "point"});
    let (status, r) = call(
        &app,
        req(Method::PUT, "/v1/layers/traffic.junctions")
            .key(browser)
            .origin("https://portal.inlights.ai")
            .json(layer.clone()),
    )
    .await;
    assert_eq!(
        (status, r["error"].as_str()),
        (StatusCode::FORBIDDEN, Some("needs_server_key"))
    );
    let (status, r) = call(
        &app,
        req(Method::PUT, "/v1/layers/parking.lots")
            .key(server)
            .json(layer.clone()),
    )
    .await;
    assert_eq!(
        (status, r["error"].as_str()),
        (StatusCode::FORBIDDEN, Some("not_owner"))
    );
    let (status, r) = call(
        &app,
        req(Method::PUT, "/v1/layers/traffic.junctions")
            .key(server)
            .json(layer.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{r}");
    assert_eq!(r["layer"]["style"]["draw"], "pie");
    let (status, _) = call(
        &app,
        req(Method::PUT, "/v1/layers/traffic.junctions")
            .key(server)
            .json(layer),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // Seed the platform's signals from lights.json: two junctions.
    let (status, r) = call(
        &app,
        req(Method::POST, "/v1/maps/layers/maps.signals/seed").admin(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{r}");
    assert_eq!(r["junctions"], 2);
    assert_eq!(r["result"]["added"], 2);

    // The live stream and the hub, before anything changes.
    let mut hub_rx = hub.subscribe(slug);
    let sse = app
        .clone()
        .oneshot(
            req(Method::GET, "/v1/live?layers=traffic.junctions")
                .key(browser)
                .origin("https://portal.inlights.ai")
                .build(),
        )
        .await
        .unwrap();
    assert_eq!(sse.status(), StatusCode::OK);
    let mut sse = sse.into_body();

    // A thing, linked to the first signalised junction.
    let thing = json!({
        "geometry": {"type": "Point", "coordinates": [73.06015, 33.70005]},
        "name": "Zero Point", "kind": "junction", "status": "online",
        "properties": {"signal_id": "sig-11", "phases": 4, "secret": "x"},
    });
    let (status, r) = call(
        &app,
        req(Method::PUT, "/v1/layers/traffic.junctions/features/J1")
            .key(server)
            .json(thing.clone()),
    )
    .await;
    assert_eq!(
        (status, r["result"].as_str()),
        (StatusCode::OK, Some("added")),
        "{r}"
    );
    let (_, r) = call(
        &app,
        req(Method::PUT, "/v1/layers/traffic.junctions/features/J1")
            .key(server)
            .json(thing),
    )
    .await;
    assert_eq!(r["result"], "unchanged");

    let mut seen = String::new();
    while !seen.contains("event: change") {
        let frame = tokio::time::timeout(Duration::from_secs(5), sse.frame())
            .await
            .expect("a live event")
            .unwrap()
            .unwrap();
        if let Ok(d) = frame.into_data() {
            seen.push_str(&String::from_utf8_lossy(&d));
        }
    }
    assert!(seen.contains(r#""fid":"traffic.junctions/J1""#), "{seen}");
    let msg = tokio::time::timeout(Duration::from_secs(5), hub_rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(msg.channel, "app:maps.traffic.junctions");
    assert_eq!(msg.data["type"], "upsert");

    // The junction it names is now linked.
    let (_, r) = call(
        &app,
        req(Method::GET, "/v1/maps/features/maps.signals/sig-11").admin(),
    )
    .await;
    assert_eq!(r["feature"]["properties"]["status"], "linked", "{r}");
    assert_eq!(r["feature"]["properties"]["status_detail"], "Zero Point");
    assert!(
        r["history"]
            .as_array()
            .unwrap()
            .iter()
            .any(|h| h["text"].as_str().unwrap().starts_with("Now Linked"))
    );

    // Status: newer applies, older does not.
    let (_, r) = call(
        &app,
        req(
            Method::PATCH,
            "/v1/layers/traffic.junctions/features/J1/status",
        )
        .key(server)
        .json(json!({"status": "offline", "detail": "no heartbeat"})),
    )
    .await;
    assert_eq!(r["applied"], true, "{r}");
    let (_, r) = call(
        &app,
        req(
            Method::PATCH,
            "/v1/layers/traffic.junctions/features/J1/status",
        )
        .key(server)
        .json(json!({"status": "online", "at": "2020-01-01T00:00:00Z"})),
    )
    .await;
    assert_eq!(r["applied"], false);

    // Live values.
    let (status, r) = call(&app, req(Method::PATCH, "/v1/layers/traffic.junctions/live").key(server)
        .json(json!({"features": {"J1": {"aspect": "green", "slice": 1}, "J9": {"aspect": "red"}}}))).await;
    assert_eq!(status, StatusCode::OK, "{r}");
    assert_eq!(
        (r["applied"].as_i64(), r["unknown"].as_i64()),
        (Some(1), Some(1))
    );
    let (_, r) = call(
        &app,
        req(Method::PATCH, "/v1/layers/traffic.junctions/live")
            .key(server)
            .json(json!({"at": "2020-01-01T00:00:00Z", "features": {"J1": {"aspect": "red"}}})),
    )
    .await;
    assert_eq!(r["stale"], 1);
    let (status, r) = call(
        &app,
        req(Method::PATCH, "/v1/layers/traffic.junctions/live")
            .key(server)
            .json(json!({"features": {"J1": {"colour": "red"}}})),
    )
    .await;
    assert_eq!(
        (status, r["error"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("refused"))
    );

    // Features, as a browser sees them, and the full shared layer.
    let (status, r) = call(
        &app,
        req(Method::GET, "/v1/features?layers=traffic.junctions")
            .key(browser)
            .origin("https://portal.inlights.ai"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{r}");
    let f = &r["features"][0];
    assert_eq!(f["id"], "traffic.junctions/J1");
    assert_eq!(f["properties"]["status"], "offline");
    assert_eq!(
        f["properties"]["live"],
        json!({"aspect": "green", "slice": 1})
    );
    assert_eq!(f["properties"]["properties"]["secret"], "x");

    // A public key sees nothing until the layer is public, then only its public fields.
    let (_, r) = call(
        &app,
        req(Method::GET, "/v1/features")
            .key(public)
            .origin("https://anyone.example"),
    )
    .await;
    assert_eq!(r["features"], json!([]));
    let (status, r) = call(
        &app,
        req(Method::PATCH, "/v1/maps/layers/traffic.junctions")
            .admin()
            .json(json!({"visibility": "public", "public_fields": ["phases"]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{r}");
    let (_, r) = call(
        &app,
        req(Method::GET, "/v1/features")
            .key(public)
            .origin("https://anyone.example"),
    )
    .await;
    assert_eq!(
        r["features"][0]["properties"]["properties"],
        json!({"phases": 4})
    );
    let (status, _) = call(
        &app,
        req(Method::PATCH, "/v1/maps/layers/traffic.junctions")
            .admin()
            .json(json!({"style": {"icon": "rocket", "minzoom": 12}})),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // Sync: the layer becomes exactly this list.
    let (status, r) = call(&app, req(Method::POST, "/v1/layers/traffic.junctions/sync").key(server).json(json!({"features": [
        {"id": "J2", "geometry": {"type": "Point", "coordinates": [73.1, 33.65]}, "name": "Faizabad"},
        {"id": "J3", "geometry": {"type": "Point", "coordinates": [73.2, 33.6]}},
    ]}))).await;
    assert_eq!(status, StatusCode::OK, "{r}");
    assert_eq!(
        r,
        json!({"added": 2, "changed": 0, "removed": 1, "unchanged": 0})
    );
    let (_, r) = call(
        &app,
        req(Method::GET, "/v1/maps/features/maps.signals/sig-11").admin(),
    )
    .await;
    assert_eq!(
        r["feature"]["properties"]["status"], "unmanaged",
        "J1 left, so its junction is unmanaged again"
    );
    let (_, r) = call(&app, req(Method::GET, "/v1/features?q=faiz").key(server)).await;
    assert_eq!(r["features"].as_array().unwrap().len(), 1);
    let (_, r) = call(
        &app,
        req(Method::GET, "/v1/features?bbox=73.15,33.5,73.3,33.62").key(server),
    )
    .await;
    assert_eq!(r["features"][0]["properties"]["id"], "J3");
    let (status, _) = call(
        &app,
        req(Method::DELETE, "/v1/layers/traffic.junctions/features/J3").key(server),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    // The style, through the key in the path, as a map loads it.
    let (status, headers, body) = send(
        &app,
        req(Method::GET, &format!("/v1/k/{browser}/style.json"))
            .origin("https://portal.inlights.ai"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        headers[header::ACCESS_CONTROL_ALLOW_ORIGIN],
        "https://portal.inlights.ai"
    );
    let style: Value = serde_json::from_slice(&body).unwrap();
    let base = format!("http://{HOST}/v1/k/{browser}");
    assert_eq!(
        style["glyphs"],
        format!("{base}/fonts/{{fontstack}}/{{range}}.pbf")
    );
    let sprite = style["sprite"].as_str().unwrap().to_owned();
    assert!(
        sprite.starts_with(&format!("{base}/sprites/inlights-")),
        "{sprite}"
    );
    let ids: Vec<&str> = style["layers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["id"].as_str().unwrap())
        .collect();
    assert!(
        ids.contains(&"things:traffic.junctions:slice-1"),
        "drawn as a pie: {ids:?}"
    );
    assert!(
        !ids.iter().any(|i| i.starts_with("things:maps.signals")),
        "signals are the console's"
    );
    let (_, _, body) = send(&app, req(Method::GET, "/v1/style.json").operator_on_maps()).await;
    let console: Value = serde_json::from_slice(&body).unwrap();
    assert!(
        console["layers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["id"] == "things:maps.signals:ring")
    );
    assert_eq!(
        console["sources"]["inlights-things"]["tiles"][0],
        format!("http://{HOST}/v1/things/{{z}}/{{x}}/{{y}}")
    );

    // The merged sprite, a font, the basemap and things tiles.
    let sprite_path = sprite.strip_prefix(&format!("http://{HOST}")).unwrap();
    let (status, headers, body) = send(
        &app,
        req(Method::GET, &format!("{sprite_path}@2x.json")).origin("https://portal.inlights.ai"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        headers[header::CACHE_CONTROL]
            .to_str()
            .unwrap()
            .contains("immutable")
    );
    let index: Value = serde_json::from_slice(&body).unwrap();
    assert!(index.get("road").is_some() && index.get("inlights-pie-6-6").is_some());
    let (status, _, body) = send(
        &app,
        req(
            Method::GET,
            &format!("/v1/k/{browser}/fonts/Noto%20Sans%20Regular/0-255.pbf"),
        )
        .origin("https://portal.inlights.ai"),
    )
    .await;
    assert_eq!(
        (status, body.as_slice()),
        (StatusCode::OK, b"glyphs".as_slice())
    );
    let (status, _, _) = send(
        &app,
        req(Method::GET, "/v1/fonts/..%2F..%2Farea.json").key(server),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, headers, body) =
        send(&app, req(Method::GET, "/v1/tiles/area/0/0/0").key(server)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_ENCODING], "gzip");
    assert_eq!(gunzip(&body), b"a basemap tile");
    let (status, _, _) = send(&app, req(Method::GET, "/v1/tiles/area/0/1/0").key(server)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (x, y) = tile_of(73.1, 33.65, 14);
    let (status, headers, body) = send(
        &app,
        req(Method::GET, &format!("/v1/things/14/{x}/{y}")).key(server),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "application/x-protobuf");
    let mvt = gunzip(&body);
    assert!(
        mvt.windows(8).any(|w| w == b"Faizabad"),
        "the tile carries the thing"
    );
    let (status, _, _) = send(&app, req(Method::GET, "/v1/things/14/0/0").key(server)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    // Data files are for server keys.
    let (status, _) = call(
        &app,
        req(Method::GET, "/v1/data/lights.json")
            .key(browser)
            .origin("https://portal.inlights.ai"),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, headers, _) = send(&app, req(Method::GET, "/v1/data/area.json").key(server)).await;
    assert_eq!(
        (status, headers[header::ETAG].to_str().unwrap()),
        (StatusCode::OK, "\"2026-11-01\"")
    );
    // No place dump in this map data: search can't be built, and says so.
    let (status, r) = call(&app, req(Method::GET, "/v1/photon/api?q=f7").key(server)).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{r}");
    assert!(
        matches!(
            r["error"].as_str(),
            Some("search_not_ready" | "search_unavailable")
        ),
        "{r}"
    );

    // The maps host's own health.
    let (status, r) = call(&app, req(Method::GET, "/healthz")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(r["data_version"], "2026-11-01");
    assert_eq!(r["services"]["tiles"], "up");

    // Usage is counted per key.
    let (_, r) = call(&app, req(Method::GET, "/v1/maps/usage").admin()).await;
    let usage = r["usage"].as_array().unwrap();
    assert!(
        usage
            .iter()
            .any(|u| u["class"] == "write" && u["count"].as_i64().unwrap() >= 5),
        "{r}"
    );
    assert!(usage.iter().any(|u| u["class"] == "things"));

    // Rotation: the old secret works for a day; revoking stops it now.
    let (_, keys) = call(&app, req(Method::GET, "/v1/maps/keys").admin()).await;
    let server_id = keys["keys"]
        .as_array()
        .unwrap()
        .iter()
        .find(|k| k["kind"] == "server")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (status, r) = call(
        &app,
        req(Method::POST, &format!("/v1/maps/keys/{server_id}/rotate")).admin(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{r}");
    let rotated = r["secret"].as_str().unwrap().to_owned();
    assert_eq!(
        call(&app, req(Method::GET, "/v1/layers").key(server))
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        call(&app, req(Method::GET, "/v1/layers").key(&rotated))
            .await
            .0,
        StatusCode::OK
    );
    call(
        &app,
        req(Method::POST, &format!("/v1/maps/keys/{server_id}/revoke")).admin(),
    )
    .await;
    assert_eq!(
        call(&app, req(Method::GET, "/v1/layers").key(server))
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );

    // Rates: a burst of 60, then 429.
    let (_, r) = call(
        &app,
        req(Method::POST, "/v1/maps/keys").admin().json(json!({
            "owner": "parking", "name": "slow", "kind": "server", "rpm": 1,
        })),
    )
    .await;
    let slow = r["secret"].as_str().unwrap().to_owned();
    for _ in 0..60 {
        assert_eq!(
            call(&app, req(Method::GET, "/v1/layers").key(&slow))
                .await
                .0,
            StatusCode::OK
        );
    }
    let (status, headers, _) = send(&app, req(Method::GET, "/v1/layers").key(&slow)).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert!(headers.contains_key(header::RETRY_AFTER));

    // The console's status page.
    let (_, r) = call(&app, req(Method::GET, "/v1/maps/status").admin()).await;
    assert_eq!(r["data"]["version"], "2026-11-01");
    assert_eq!(r["things"], 3, "{r}");

    let _ = std::fs::remove_dir_all(&data);
}

/// With no maps hostname, Floor's own hostname answers the maps API under `/maps`, and the
/// style's URLs point there. The rest of `/maps` is the console's.
#[sqlx::test(migrator = "MIGRATOR")]
async fn the_maps_api_under_floors_own_hostname(db: PgPool) {
    let data = std::env::temp_dir().join(format!("floor-maps-{}", uuid::Uuid::now_v7().simple()));
    write_data(&data);
    let identity = IdentityState::new(
        db.clone(),
        AdminToken::new(ADMIN),
        SecretBox::from_base64(KEY).unwrap(),
        "http://floor.test",
    );
    let maps = MapsState::new(
        db.clone(),
        identity,
        MapsConfig {
            own_hosts: vec!["Floor.test".into()],
            public_url: "http://floor.test/maps/".into(),
            data_dir: Some(data.clone()),
            ..MapsConfig::default()
        },
    );
    maps.start().await.unwrap();
    let app = Router::new()
        .fallback(|| async { (StatusCode::IM_A_TEAPOT, "the Floor API or the console") })
        .layer(axum::middleware::from_fn_with_state(
            (maps.clone(), floor_maps::api::router(maps.clone())),
            floor_maps::api::serve,
        ));
    let on_floor = |method: Method, path: &str| {
        let mut c = req(method, path).operator_on_maps();
        c.host = "floor.test";
        c
    };

    let (status, r) = call(&app, on_floor(Method::GET, "/maps/healthz")).await;
    assert_eq!(status, StatusCode::OK, "{r}");
    assert_eq!(r["data_version"], "2026-11-01");

    let (status, _, body) = send(&app, on_floor(Method::GET, "/maps/v1/style.json?x=1")).await;
    assert_eq!(status, StatusCode::OK);
    let style: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        style["sources"]["area"]["tiles"][0],
        "http://floor.test/maps/v1/tiles/area/{z}/{x}/{y}"
    );
    let (status, headers, body) =
        send(&app, on_floor(Method::GET, "/maps/v1/tiles/area/0/0/0")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_ENCODING], "gzip");
    assert_eq!(gunzip(&body), b"a basemap tile");
    let (status, r) = call(&app, on_floor(Method::GET, "/maps/v1/nothing")).await;
    assert_eq!(
        (status, r["error"].as_str()),
        (StatusCode::NOT_FOUND, Some("not_found"))
    );

    // Not the maps API: the console's pages, Floor's /v1, and other hostnames.
    for path in [
        "/maps",
        "/maps/",
        "/maps/keys",
        "/maps/v1",
        "/mapsv1/style.json",
        "/v1/style.json",
    ] {
        let (status, _, _) = send(&app, on_floor(Method::GET, path)).await;
        assert_eq!(status, StatusCode::IM_A_TEAPOT, "{path}");
    }
    let mut elsewhere = on_floor(Method::GET, "/maps/v1/style.json");
    elsewhere.host = "site.example";
    let (status, _, _) = send(&app, elsewhere).await;
    assert_eq!(status, StatusCode::IM_A_TEAPOT);

    let _ = std::fs::remove_dir_all(&data);
}
