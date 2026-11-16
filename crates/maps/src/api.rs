//! The version 1 maps API, answered on Floor's own hostname under `/maps` and on the maps
//! hostnames, before anything else in floord sees the request. A key comes in the `X-Inlights-Key` header, as `?key=`, or as the path prefix
//! `/v1/k/{key}/…` (what the style's own URLs use, since a map cannot add headers). A Floor
//! operator's bearer token works too: the console's map sees every layer.

use std::collections::HashSet;
use std::io::Write as _;
use std::time::Instant;

use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, Path, Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post, put};
use axum::{Extension, Json, Router};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use time::OffsetDateTime;
use tower::ServiceExt as _;

use crate::access::Caller;
use crate::error::MapsError;
use crate::keys::{Kind, class};
use crate::live::Change;
use crate::service::Query as FeatureQuery;
use crate::things::{In, public_feature};
use crate::{MapsState, sprite};

/// The key from `/v1/k/{key}/…`.
#[derive(Clone)]
struct KeyFromPath(String);

/// Answers the maps API: everything on a maps hostname, and `/maps/v1/…` and `/maps/healthz` on
/// Floor's own hostname (with `/maps` taken off). Everything else goes on to floord.
pub async fn serve(
    State((s, router)): State<(MapsState, Router)>,
    mut req: Request,
    next: Next,
) -> Response {
    let host = req
        .uri()
        .host()
        .map(str::to_owned)
        .or_else(|| {
            req.headers()
                .get(header::HOST)
                .and_then(|h| h.to_str().ok())
                .map(|h| h.rsplit_once(':').map(|(h, _)| h).unwrap_or(h).to_owned())
        })
        .unwrap_or_default()
        .to_ascii_lowercase();
    if s.serves(&host) {
        // The whole hostname is the maps API.
    } else if s.serves_under_prefix(&host)
        && let Some(uri) = unprefixed(req.uri())
    {
        *req.uri_mut() = uri;
    } else {
        return next.run(req).await;
    }
    match router.oneshot(req).await {
        Ok(r) => r,
        Err(never) => match never {},
    }
}

/// `/maps/v1/…` and `/maps/healthz` without `/maps`, with the query kept; `None` for anything
/// else under `/maps`, which is the console's.
fn unprefixed(uri: &Uri) -> Option<Uri> {
    let rest = uri.path().strip_prefix(crate::PREFIX)?;
    if !(rest == "/healthz" || rest.starts_with("/v1/")) {
        return None;
    }
    let query = uri.query().map(|q| format!("?{q}")).unwrap_or_default();
    format!("{rest}{query}").parse().ok()
}

/// Everything a maps hostname answers.
pub fn router(s: MapsState) -> Router {
    let v1 = Router::new()
        .route("/v1/style.json", get(style))
        .route("/v1/tiles/area/{z}/{x}/{y}", get(area_tile))
        .route("/v1/things/{z}/{x}/{y}", get(things_tile))
        .route("/v1/fonts/{*path}", get(fonts))
        .route("/v1/sprites/{*path}", get(sprites))
        .route("/v1/photon/{endpoint}", get(search))
        .route("/v1/valhalla/status", get(route_status))
        .route(
            "/v1/valhalla/{action}",
            post(route).layer(DefaultBodyLimit::max(1 << 20)),
        )
        .route("/v1/data/{name}", get(data_file))
        .route("/v1/layers", get(list_layers))
        .route("/v1/layers/{layer}", put(put_layer))
        .route(
            "/v1/layers/{layer}/features/{id}",
            put(put_feature).delete(delete_feature),
        )
        .route(
            "/v1/layers/{layer}/features/{id}/status",
            patch(patch_status),
        )
        .route(
            "/v1/layers/{layer}/live",
            patch(patch_live).layer(DefaultBodyLimit::max(2 << 20)),
        )
        .route(
            "/v1/layers/{layer}/sync",
            post(sync_layer).layer(DefaultBodyLimit::max(64 << 20)),
        )
        .route("/v1/features", get(features))
        .route("/v1/live", get(live))
        .fallback(|| async { MapsError::new(404, "not_found", "There is no such maps endpoint.") })
        .layer(middleware::from_fn_with_state(s.clone(), guard))
        .with_state(s.clone());
    Router::new()
        .route("/healthz", get(healthz))
        .fallback_service(v1)
        .layer(middleware::map_request(key_from_path))
        .with_state(s)
}

/// `/v1/k/{key}/style.json` is `/v1/style.json` with that key.
async fn key_from_path(mut req: Request) -> Request {
    let path = req.uri().path();
    if let Some(rest) = path.strip_prefix("/v1/k/")
        && let Some((key, rest)) = rest.split_once('/')
    {
        let key = key.to_owned();
        let query = req
            .uri()
            .query()
            .map(|q| format!("?{q}"))
            .unwrap_or_default();
        if let Ok(uri) = format!("/v1/{rest}{query}").parse::<Uri>() {
            *req.uri_mut() = uri;
            req.extensions_mut().insert(KeyFromPath(key));
        }
    }
    req
}

fn query_key(uri: &Uri) -> Option<String> {
    url::form_urlencoded::parse(uri.query().unwrap_or("").as_bytes())
        .find(|(k, _)| k == "key")
        .map(|(_, v)| v.into_owned())
}

fn header_str(h: &HeaderMap, name: header::HeaderName) -> &str {
    h.get(name).and_then(|v| v.to_str().ok()).unwrap_or("")
}

/// What a request is for, and whether only a server key may make it.
fn classify(method: &Method, path: &str) -> (&'static str, bool) {
    match path {
        "/v1/style.json" => (class::STYLE, false),
        p if p.starts_with("/v1/tiles/") => (class::TILES, false),
        p if p.starts_with("/v1/fonts/") || p.starts_with("/v1/sprites/") => (class::FONTS, false),
        p if p.starts_with("/v1/things/") => (class::THINGS, false),
        "/v1/live" => (class::LIVE, false),
        p if p.starts_with("/v1/photon/") => (class::SEARCH, false),
        "/v1/valhalla/route" => (class::ROUTE, false),
        p if p.starts_with("/v1/valhalla/") => (class::ROUTE, true),
        p if p.starts_with("/v1/data/") => (class::DATA, true),
        p if p.starts_with("/v1/layers") && method != Method::GET => (class::WRITE, true),
        _ => (class::FEATURES, false),
    }
}

fn allow_origin(res: &mut Response, origin: &str) {
    if let Ok(v) = HeaderValue::from_str(origin) {
        res.headers_mut()
            .insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, v);
        res.headers_mut()
            .append(header::VARY, HeaderValue::from_static("Origin"));
    }
}

async fn guard(State(s): State<MapsState>, mut req: Request, next: Next) -> Response {
    let origin = header_str(req.headers(), header::ORIGIN).to_owned();
    if req.method() == Method::OPTIONS {
        let mut res = StatusCode::NO_CONTENT.into_response();
        if !origin.is_empty() {
            allow_origin(&mut res, &origin);
            let h = res.headers_mut();
            h.insert(
                header::ACCESS_CONTROL_ALLOW_METHODS,
                HeaderValue::from_static("GET, POST, PUT, PATCH, DELETE"),
            );
            h.insert(
                header::ACCESS_CONTROL_ALLOW_HEADERS,
                HeaderValue::from_static("X-Inlights-Key, Content-Type, Authorization"),
            );
            h.insert(
                header::ACCESS_CONTROL_MAX_AGE,
                HeaderValue::from_static("600"),
            );
        }
        return res;
    }
    let secret = req
        .extensions()
        .get::<KeyFromPath>()
        .map(|k| k.0.clone())
        .or_else(|| {
            req.headers()
                .get("x-inlights-key")
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned)
        })
        .or_else(|| query_key(req.uri()))
        .unwrap_or_default();

    // The console: a Floor operator's own token, no key.
    if secret.is_empty()
        && let Some(token) = floor_identity::auth::bearer(&req)
    {
        let token = token.to_owned();
        let p = match floor_identity::auth::operator(
            &s.identity,
            Some(&token),
            floor_identity::auth::Access::Read,
            floor_identity::auth::Reach::area(floor_identity::auth::Area::Maps),
        )
        .await
        {
            Ok(p) => p,
            Err(e) => return e.into_response(),
        };
        // Operators change maps through the Floor API (/v1/maps), where it is audited; here
        // they only look.
        if !matches!(*req.method(), Method::GET | Method::HEAD) {
            return MapsError::new(
                403,
                "read_only",
                "Change maps from the console or /v1/maps on the Floor API.",
            )
            .into_response();
        }
        req.extensions_mut().insert(Caller::Operator(p.actor()));
        let mut res = next.run(req).await;
        if !origin.is_empty() {
            allow_origin(&mut res, &origin);
        }
        return res;
    }

    let now = OffsetDateTime::now_utc();
    let Some(key) = s.keys.lookup(&secret, now) else {
        return MapsError::new(
            401,
            "unknown_key",
            "This request needs a working Inlights Maps key.",
        )
        .into_response();
    };
    let (what, server_only) = classify(req.method(), req.uri().path());
    let referer = header_str(req.headers(), header::REFERER).to_owned();
    let mut res = if let Err(why) = key.allowed_from(&origin, &referer) {
        MapsError::new(403, "wrong_site", why).into_response()
    } else if server_only && key.kind != Kind::Server {
        MapsError::new(403, "needs_server_key", "This needs a server key.").into_response()
    } else if let Err(wait) = s.keys.allow(&key) {
        let secs = wait.as_secs() + 1;
        let mut r = MapsError::new(
            429,
            "rate_limited",
            format!("This key is over its requests a minute. Try again in {secs} s."),
        )
        .into_response();
        r.headers_mut()
            .insert(header::RETRY_AFTER, HeaderValue::from(secs));
        r
    } else {
        req.extensions_mut().insert(Caller::Key(key.clone()));
        next.run(req).await
    };
    if !origin.is_empty() {
        allow_origin(&mut res, &origin);
    }
    s.usage.record(key.id, what, res.status().as_u16(), now);
    res
}

fn parse<T: DeserializeOwned>(body: &Bytes) -> Result<T, MapsError> {
    serde_json::from_slice(body).map_err(|e| {
        MapsError::new(
            400,
            "bad_json",
            format!("The body is not what this takes: {e}."),
        )
    })
}

/// What the style's own URLs start with for this caller.
fn base_url(s: &MapsState, caller: &Caller, req_key: Option<String>) -> String {
    match (caller, req_key) {
        (Caller::Key(_), Some(k)) if !k.is_empty() => {
            format!("{}/v1/k/{k}", s.config.public_url)
        }
        _ => format!("{}/v1", s.config.public_url),
    }
}

fn no_map_data() -> MapsError {
    MapsError::new(
        503,
        "no_map_data",
        "The map data is not on this server yet.",
    )
}

async fn style(
    State(s): State<MapsState>,
    Extension(caller): Extension<Caller>,
    key: Option<Extension<KeyFromPath>>,
    headers: HeaderMap,
    uri: Uri,
) -> Result<Response, MapsError> {
    let v = s.data.current().await.map_err(|e| {
        tracing::warn!(error = %e, "style");
        no_map_data()
    })?;
    let secret = key
        .map(|k| k.0.0)
        .or_else(|| {
            headers
                .get("x-inlights-key")
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned)
        })
        .or_else(|| query_key(&uri));
    let base = base_url(&s, &caller, secret);
    let drawn = s.registry.drawn(&caller);
    let body = crate::style::build(
        &v.style,
        &base,
        v.sprite.as_ref().map(|sp| sp.name.as_str()),
        &drawn,
        &crate::style::Base {
            icons: &v.icons,
            font: &v.font,
        },
    )
    .map_err(|e| {
        tracing::warn!(error = %e, "style");
        no_map_data()
    })?;
    Ok((
        [
            (header::CONTENT_TYPE, "application/json"),
            (header::CACHE_CONTROL, "private, max-age=60"),
        ],
        body,
    )
        .into_response())
}

fn tile_coord(z: &str, x: &str, y: &str) -> Option<(u8, u32, u32)> {
    let int = |s: &str| {
        (!s.is_empty() && s.len() <= 8 && s.bytes().all(|c| c.is_ascii_digit()))
            .then(|| s.parse::<u32>().ok())
            .flatten()
    };
    let (z, x, y) = (int(z)?, int(x)?, int(y)?);
    if z > 24 || x >= 1 << z || y >= 1 << z {
        return None;
    }
    Some((z as u8, x, y))
}

fn tile_not_found() -> Response {
    StatusCode::NOT_FOUND.into_response()
}

async fn area_tile(
    State(s): State<MapsState>,
    Path((z, x, y)): Path<(String, String, String)>,
) -> Result<Response, MapsError> {
    let Some((z, x, y)) = tile_coord(&z, &x, &y) else {
        return Ok(tile_not_found());
    };
    let v = s.data.current().await.map_err(|_| no_map_data())?;
    let Some(tiles) = &v.tiles else {
        return Err(no_map_data());
    };
    let coord = pmtiles::TileCoord::new(z, x, y).map_err(|_| no_map_data())?;
    let tile = tiles.get_tile(coord).await.map_err(|e| {
        tracing::warn!(error = %e, "reading the basemap");
        MapsError::new(
            502,
            "upstream_unreachable",
            "This part of the map is not answering right now. Try again shortly.",
        )
    })?;
    let cache = "public, max-age=604800";
    let Some(bytes) = tile else {
        return Ok(([(header::CACHE_CONTROL, cache)], StatusCode::NO_CONTENT).into_response());
    };
    let h = tiles.get_header();
    let mut res = (
        [
            (header::CONTENT_TYPE, h.tile_type.content_type()),
            (header::CACHE_CONTROL, cache),
        ],
        Body::from(bytes),
    )
        .into_response();
    if let Some(enc) = h.tile_compression.content_encoding() {
        res.headers_mut()
            .insert(header::CONTENT_ENCODING, HeaderValue::from_static(enc));
    }
    Ok(res)
}

async fn things_tile(
    State(s): State<MapsState>,
    Extension(caller): Extension<Caller>,
    Path((z, x, y)): Path<(String, String, String)>,
    headers: HeaderMap,
) -> Result<Response, MapsError> {
    let Some((z, x, y)) = tile_coord(&z, &x, &y) else {
        return Ok(tile_not_found());
    };
    let drawn = s.registry.drawn(&caller);
    let ids: Vec<String> = drawn.iter().map(|l| l.id.clone()).collect();
    // A public key sees `phases` only where the layer makes it public.
    let phased: Vec<String> = drawn
        .iter()
        .filter(|l| !caller.public_only() || l.public_fields.iter().any(|f| f == "phases"))
        .map(|l| l.id.clone())
        .collect();
    if ids.is_empty() {
        return Ok((
            [(header::CACHE_CONTROL, "max-age=15")],
            StatusCode::NO_CONTENT,
        )
            .into_response());
    }
    let mvt: Option<Vec<u8>> = sqlx::query_scalar("SELECT maps.things($1, $2, $3, $4, $5)")
        .bind(i32::from(z))
        .bind(x as i32)
        .bind(y as i32)
        .bind(&ids)
        .bind(&phased)
        .fetch_one(&s.db)
        .await?;
    let cache = "private, max-age=15";
    let mvt = mvt.unwrap_or_default();
    if mvt.is_empty() {
        return Ok(([(header::CACHE_CONTROL, cache)], StatusCode::NO_CONTENT).into_response());
    }
    let gzip = header_str(&headers, header::ACCEPT_ENCODING).contains("gzip");
    let mut res = if gzip {
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        let _ = e.write_all(&mvt);
        let body = e.finish().unwrap_or_default();
        let mut r = Body::from(body).into_response();
        r.headers_mut()
            .insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
        r
    } else {
        Body::from(mvt).into_response()
    };
    let h = res.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/x-protobuf"),
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    Ok(res)
}

fn content_type(path: &str) -> &'static str {
    match path.rsplit('.').next() {
        Some("pbf" | "mvt") => "application/x-protobuf",
        Some("json") => "application/json",
        Some("png") => "image/png",
        _ => "application/octet-stream",
    }
}

async fn asset(s: &MapsState, dir: &str, rel: &str) -> Result<Response, MapsError> {
    let v = s.data.current().await.map_err(|_| no_map_data())?;
    let Some(path) = v.path(&format!("assets/{dir}/{rel}")) else {
        return Ok(tile_not_found());
    };
    match tokio::fs::read(&path).await {
        Ok(b) => Ok((
            [
                (header::CONTENT_TYPE, content_type(rel)),
                (header::CACHE_CONTROL, "public, max-age=86400"),
            ],
            b,
        )
            .into_response()),
        Err(_) => Ok(tile_not_found()),
    }
}

async fn fonts(
    State(s): State<MapsState>,
    Path(path): Path<String>,
) -> Result<Response, MapsError> {
    asset(&s, "fonts", &path).await
}

async fn sprites(
    State(s): State<MapsState>,
    Path(path): Path<String>,
) -> Result<Response, MapsError> {
    if let Some((name, file)) = path.split_once('/')
        && name.starts_with(sprite::SPRITE_PREFIX)
    {
        let v = s.data.current().await.map_err(|_| no_map_data())?;
        let Some(set) = &v.sprite else {
            return Ok(tile_not_found());
        };
        let Some(body) = set.files.get(file) else {
            return Ok(tile_not_found());
        };
        // An old name still answers (a map loaded before a new data version), but isn't kept.
        let cache = if name == set.name {
            "public, max-age=31536000, immutable"
        } else {
            "no-cache"
        };
        return Ok((
            [
                (header::CONTENT_TYPE, content_type(file)),
                (header::CACHE_CONTROL, cache),
            ],
            body.clone(),
        )
            .into_response());
    }
    asset(&s, "sprites", &path).await
}

async fn search(
    State(s): State<MapsState>,
    Path(endpoint): Path<String>,
    Query(q): Query<Vec<(String, String)>>,
    headers: HeaderMap,
) -> Response {
    if endpoint != "api" && endpoint != "reverse" {
        return tile_not_found();
    }
    let version = match s.data.current().await {
        Ok(v) => v,
        Err(_) => {
            return MapsError::new(
                503,
                "not_configured",
                "Search needs map data on this server.",
            )
            .into_response();
        }
    };
    let places = match s.places.get(&version.dir).await {
        crate::places::Ready::Yes(p) => p,
        crate::places::Ready::Building => {
            let mut r = MapsError::new(
                503,
                "search_not_ready",
                "Place search is indexing this map data; try again in a minute.",
            )
            .into_response();
            r.headers_mut()
                .insert(header::RETRY_AFTER, HeaderValue::from_static("30"));
            return r;
        }
        crate::places::Ready::Failed(e) => {
            tracing::warn!(error = %e, "place search is unavailable");
            return MapsError::new(
                503,
                "search_unavailable",
                "Place search isn't available on this server.",
            )
            .into_response();
        }
    };
    let mut params = crate::places::Params::parse(&q);
    params.limit = params.limit.min(20);
    // No `lang`: the browser's languages, as Photon reads them (English or Urdu, else local).
    if q.iter().all(|(k, _)| k != "lang") {
        let accept = header_str(&headers, header::ACCEPT_LANGUAGE).to_ascii_lowercase();
        params.lang = accept
            .split(',')
            .map(|l| l.split(';').next().unwrap_or("").trim())
            .map(|l| l.split('-').next().unwrap_or(""))
            .find(|l| matches!(*l, "en" | "ur"))
            .unwrap_or("")
            .to_owned();
    }
    // Search stays inside the map data's area.
    if endpoint == "api" && version.area.bbox != [0.0; 4] {
        let asked = q
            .iter()
            .find(|(k, _)| k == "bbox")
            .map(|(_, v)| v.as_str())
            .unwrap_or("");
        let clamped = crate::upstream::clamp_bbox(asked, version.area.bbox);
        let v: Vec<f64> = clamped.split(',').filter_map(|x| x.parse().ok()).collect();
        params.bbox =
            (v.len() == 4 && v[0] < v[2] && v[1] < v[3]).then(|| [v[0], v[1], v[2], v[3]]);
    }
    let reverse = endpoint == "reverse";
    if reverse && q.iter().all(|(k, _)| k != "limit") {
        params.limit = 1;
    }
    let res = tokio::task::spawn_blocking(move || {
        if reverse {
            places.reverse(&params)
        } else {
            places.search(&params)
        }
    })
    .await;
    match res {
        Ok(Ok(body)) => (
            [(header::CACHE_CONTROL, "private, max-age=60")],
            axum::Json(body),
        )
            .into_response(),
        Ok(Err(e)) => {
            tracing::warn!(error = %e, "place search failed");
            MapsError::new(500, "search_failed", "Place search failed.").into_response()
        }
        Err(e) => {
            tracing::warn!(error = %e, "place search panicked");
            MapsError::new(500, "search_failed", "Place search failed.").into_response()
        }
    }
}

const ROUTE_ACTIONS: [&str; 4] = ["route", "locate", "trace_attributes", "trace_route"];

async fn route(
    State(s): State<MapsState>,
    Path(action): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if !ROUTE_ACTIONS.contains(&action.as_str()) {
        return MapsError::new(
            404,
            "unknown_action",
            "Routing answers route, locate, trace_attributes, trace_route and status.",
        )
        .into_response();
    }
    s.upstreams.route(&headers, &action, Some(body)).await
}

async fn route_status(State(s): State<MapsState>, headers: HeaderMap) -> Response {
    s.upstreams.route(&headers, "status", None).await
}

async fn data_file(
    State(s): State<MapsState>,
    Path(name): Path<String>,
    headers: HeaderMap,
) -> Result<Response, MapsError> {
    if !["area.json", "aliases.json", "lights.json"].contains(&name.as_str()) {
        return Ok(tile_not_found());
    }
    let v = s.data.current().await.map_err(|_| no_map_data())?;
    let etag = format!("\"{}\"", v.area.version);
    if header_str(&headers, header::IF_NONE_MATCH) == etag {
        return Ok(StatusCode::NOT_MODIFIED.into_response());
    }
    let Some(path) = v.path(&name) else {
        return Ok(tile_not_found());
    };
    let Ok(body) = tokio::fs::read(path).await else {
        return Ok(tile_not_found());
    };
    let mut res = (
        [
            (header::CONTENT_TYPE, "application/json"),
            (header::CACHE_CONTROL, "private, max-age=300"),
        ],
        body,
    )
        .into_response();
    if let Ok(e) = HeaderValue::from_str(&etag) {
        res.headers_mut().insert(header::ETAG, e);
    }
    Ok(res)
}

async fn list_layers(
    State(s): State<MapsState>,
    Extension(caller): Extension<Caller>,
) -> Json<Value> {
    let out: Vec<Value> = s
        .registry
        .visible(&caller)
        .iter()
        .map(|l| {
            json!({
                "id": l.id, "name": l.name, "owner": l.owner, "owner_name": l.owner_name,
                "geometry_type": l.geometry_type, "visibility": l.visibility,
                "public_fields": l.public_fields, "style": l.style,
            })
        })
        .collect();
    Json(json!({"layers": out}))
}

#[derive(Deserialize)]
struct PutLayer {
    #[serde(default)]
    name: String,
    #[serde(default)]
    geometry_type: String,
}

async fn put_layer(
    State(s): State<MapsState>,
    Extension(caller): Extension<Caller>,
    Path(layer): Path<String>,
    body: Bytes,
) -> Result<Response, MapsError> {
    let b: PutLayer = parse(&body)?;
    let (l, created) = s
        .ensure_layer(&caller, &layer, &b.name, &b.geometry_type)
        .await?;
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(json!({"layer": *l}))).into_response())
}

async fn put_feature(
    State(s): State<MapsState>,
    Extension(caller): Extension<Caller>,
    Path((layer, id)): Path<(String, String)>,
    body: Bytes,
) -> Result<Json<Value>, MapsError> {
    let input: In = parse(&body)?;
    let state = s.put(&caller, &layer, &id, &input).await?;
    Ok(Json(json!({"result": state.as_str()})))
}

#[derive(Deserialize)]
struct StatusBody {
    #[serde(default)]
    status: String,
    #[serde(default)]
    detail: String,
    #[serde(default, with = "time::serde::rfc3339::option")]
    at: Option<OffsetDateTime>,
}

async fn patch_status(
    State(s): State<MapsState>,
    Extension(caller): Extension<Caller>,
    Path((layer, id)): Path<(String, String)>,
    body: Bytes,
) -> Result<Json<Value>, MapsError> {
    let b: StatusBody = parse(&body)?;
    if b.status.is_empty() {
        return Err(MapsError::new(422, "refused", "A status is required."));
    }
    let applied = s
        .set_status(&caller, &layer, &id, &b.status, &b.detail, b.at)
        .await?;
    Ok(Json(json!({"applied": applied})))
}

#[derive(Deserialize)]
struct LiveBody {
    #[serde(default, with = "time::serde::rfc3339::option")]
    at: Option<OffsetDateTime>,
    features: Option<serde_json::Map<String, Value>>,
}

async fn patch_live(
    State(s): State<MapsState>,
    Extension(caller): Extension<Caller>,
    Path(layer): Path<String>,
    body: Bytes,
) -> Result<Json<Value>, MapsError> {
    let b: LiveBody = parse(&body)?;
    let Some(features) = b.features else {
        return Err(MapsError::new(
            422,
            "refused",
            "features is an object of ids and their live values.",
        ));
    };
    let res = s.set_live(&caller, &layer, b.at, &features).await?;
    Ok(Json(serde_json::to_value(res).unwrap_or_default()))
}

async fn delete_feature(
    State(s): State<MapsState>,
    Extension(caller): Extension<Caller>,
    Path((layer, id)): Path<(String, String)>,
) -> Result<StatusCode, MapsError> {
    s.delete(&caller, &layer, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct SyncBody {
    #[serde(default)]
    features: Vec<In>,
}

async fn sync_layer(
    State(s): State<MapsState>,
    Extension(caller): Extension<Caller>,
    Path(layer): Path<String>,
    body: Bytes,
) -> Result<Json<Value>, MapsError> {
    let b: SyncBody = parse(&body)?;
    let res = s.sync(&caller, &layer, &b.features).await?;
    Ok(Json(serde_json::to_value(res).unwrap_or_default()))
}

/// `layers`, `bbox` (west,south,east,north), `q` and `limit`.
pub(crate) fn feature_query(q: &[(String, String)]) -> Result<FeatureQuery, MapsError> {
    let mut out = FeatureQuery::default();
    for (k, v) in q {
        match k.as_str() {
            "q" => out.q = v.clone(),
            "layers" => {
                out.layers = v
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect()
            }
            "bbox" if !v.trim().is_empty() => {
                let parts: Vec<f64> = v
                    .split(',')
                    .map(|p| p.trim().parse::<f64>())
                    .collect::<Result<_, _>>()
                    .map_err(|_| {
                        MapsError::new(422, "bad_bbox", "bbox is west,south,east,north.")
                    })?;
                let b: [f64; 4] = parts.try_into().map_err(|_| {
                    MapsError::new(422, "bad_bbox", "bbox is west,south,east,north.")
                })?;
                out.bbox = Some(b);
            }
            "limit" if !v.is_empty() => {
                out.limit = v
                    .parse()
                    .map_err(|_| MapsError::new(422, "bad_limit", "limit is a number."))?;
            }
            _ => {}
        }
    }
    Ok(out)
}

async fn features(
    State(s): State<MapsState>,
    Extension(caller): Extension<Caller>,
    Query(q): Query<Vec<(String, String)>>,
) -> Result<Response, MapsError> {
    let fs = s.features(&caller, feature_query(&q)?).await?;
    Ok((
        [(header::CONTENT_TYPE, "application/geo+json")],
        serde_json::to_vec(&json!({"type": "FeatureCollection", "features": fs}))
            .unwrap_or_default(),
    )
        .into_response())
}

async fn live(
    State(s): State<MapsState>,
    Extension(caller): Extension<Caller>,
    Query(q): Query<Vec<(String, String)>>,
) -> Response {
    let want: HashSet<String> = q
        .iter()
        .filter(|(k, _)| k == "layers")
        .flat_map(|(_, v)| v.split(',').map(|s| s.trim().to_owned()))
        .filter(|s| !s.is_empty())
        .collect();
    let registry = s.registry.clone();
    let caller_for_check = caller.clone();
    let filter = move |c: &Change| -> Option<Change> {
        if !want.is_empty() && !want.contains(&c.layer) {
            return None;
        }
        let l = registry.get(&c.layer)?;
        if !caller.can_see(&l.owner, l.visibility) {
            return None;
        }
        if caller.public_only() {
            let mut c = c.clone();
            c.feature = c.feature.as_ref().map(|f| public_feature(&l, f));
            return Some(c);
        }
        Some(c.clone())
    };
    let keys = s.keys.clone();
    let key_id = match &caller_for_check {
        Caller::Key(k) => Some(k.id),
        _ => None,
    };
    let allowed = move || key_id.is_none_or(|id| keys.still_works(id, OffsetDateTime::now_utc()));
    let mut res = s.broker.serve(filter, allowed).into_response();
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res.headers_mut()
        .insert("x-accel-buffering", HeaderValue::from_static("no"));
    res
}

/// Whether the database answers, which map data is current, and whether search and routes do.
async fn healthz(State(s): State<MapsState>) -> Response {
    let started = Instant::now();
    let db = sqlx::query_scalar::<_, i32>("SELECT 1")
        .fetch_one(&s.db)
        .await
        .is_ok();
    let data = s.data.current().await;
    let routing = s.upstreams.up().await;
    let search = data.as_ref().ok().and_then(|v| s.places.status(&v.dir));
    let word = |b: Option<bool>| match b {
        Some(true) => "up",
        Some(false) => "down",
        None => "off",
    };
    let body = json!({
        "ok": db,
        "database": if db { "up" } else { "down" },
        "data_version": data.as_ref().map(|v| v.area.version.clone()).unwrap_or_default(),
        "map_data": data.is_ok(),
        "services": {
            "tiles": word(data.as_ref().ok().map(|v| v.tiles.is_some())),
            "routing": word(routing),
            "search": word(search),
        },
        "ms": started.elapsed().as_millis() as u64,
    });
    let status = if db {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    (status, Json(body)).into_response()
}
