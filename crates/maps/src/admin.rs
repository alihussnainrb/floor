//! Operators manage maps under `/v1/maps` on the Floor API (the console's Map section): the map
//! data and services, owners, layers and their style, keys and their usage, and the platform's
//! own signals layer.

use std::collections::BTreeMap;

use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, patch, post, put};
use axum::{Extension, Json, Router};
use floor_core::{Error, Result};
use floor_identity::Principal;
use serde::Deserialize;
use serde_json::{Value, json};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::MapsState;
use crate::access::Caller;
use crate::keys::{self, Kind};
use crate::layers::{SIGNALS_LAYER, valid_owner_id};
use crate::service::Patch;
use crate::things::In;

pub fn operator_router(s: MapsState) -> Router {
    Router::new()
        .route("/maps/status", get(status))
        .route("/maps/owners", get(owners).post(create_owner))
        .route("/maps/owners/{id}", patch(update_owner))
        .route("/maps/layers", get(layers))
        .route("/maps/layers/{id}", patch(update_layer))
        .route(
            "/maps/layers/{id}/seed",
            post(seed).layer(DefaultBodyLimit::max(1 << 20)),
        )
        .route(
            "/maps/layers/{layer}/features/{id}",
            put(put_feature).delete(delete_feature),
        )
        .route("/maps/features", get(features))
        .route("/maps/features/{layer}/{id}", get(feature))
        .route("/maps/keys", get(list_keys).post(create_key))
        .route("/maps/keys/{id}", patch(update_key))
        .route("/maps/keys/{id}/rotate", post(rotate_key))
        .route("/maps/keys/{id}/revoke", post(revoke_key))
        .route("/maps/usage", get(usage))
        .route("/maps/data", get(data_versions))
        .route("/maps/data/{version}/use", post(use_version))
        .with_state(s)
}

fn operator(p: &Principal) -> Caller {
    Caller::Operator(p.actor())
}

async fn status(State(s): State<MapsState>) -> Result<Json<Value>> {
    let data = s.data.current().await;
    let routing = s.upstreams.up().await;
    let search = data.as_ref().ok().and_then(|v| s.places.status(&v.dir));
    let word = |b: Option<bool>| match b {
        Some(true) => "up",
        Some(false) => "down",
        None => "off",
    };
    let counts = s.counts().await?;
    let things: i64 = counts.values().flat_map(|m| m.values()).sum();
    Ok(Json(json!({
        "public_url": s.config.public_url,
        "hostnames": s.config.hostnames,
        "data": match &data {
            Ok(v) => json!({
                "ok": true,
                "version": v.area.version,
                "area": v.area,
                "dir": v.dir.display().to_string(),
                "sprite": v.sprite.as_ref().map(|sp| sp.name.clone()),
                "sprite_error": v.sprite_error,
                "tiles": v.tiles.is_some(),
                "tiles_error": v.tiles_error,
            }),
            Err(e) => json!({"ok": false, "error": e}),
        },
        "services": {
            "tiles": word(data.as_ref().ok().map(|v| v.tiles.is_some())),
            "routing": word(routing),
            "search": word(search),
        },
        "layers": s.registry.all().len(),
        "things": things,
        "keys": keys::all_keys(&s.db).await?.iter().filter(|k| k.working(OffsetDateTime::now_utc())).count(),
        "live_listeners": s.broker.listeners(),
    })))
}

async fn owners(State(s): State<MapsState>) -> Result<Json<Value>> {
    s.owners.load(&s.db).await?;
    let out: Vec<Value> = s
        .owners
        .all()
        .into_iter()
        .map(|o| json!({"id": o.id, "name": o.name, "project": o.project}))
        .collect();
    Ok(Json(json!({"owners": out})))
}

#[derive(Deserialize)]
struct OwnerBody {
    id: Option<String>,
    name: Option<String>,
    /// A Floor project's slug; "" unlinks it.
    project: Option<String>,
}

async fn project_id(s: &MapsState, slug: &str) -> Result<Option<Uuid>> {
    if slug.is_empty() {
        return Ok(None);
    }
    let id: Option<Uuid> = sqlx::query_scalar("SELECT id FROM core.projects WHERE slug = $1")
        .bind(slug)
        .fetch_optional(&s.db)
        .await?;
    id.map(Some)
        .ok_or_else(|| Error::not_found(format!("project {slug}")))
}

fn check_name(name: &str) -> Result<String> {
    let n = name.trim();
    if n.is_empty() || n.chars().count() > 80 {
        return Err(Error::invalid("a name is 1 to 80 characters"));
    }
    Ok(n.to_owned())
}

async fn create_owner(
    State(s): State<MapsState>,
    Json(b): Json<OwnerBody>,
) -> Result<(StatusCode, Json<Value>)> {
    let id = b.id.unwrap_or_default();
    if !valid_owner_id(&id) {
        return Err(Error::invalid(
            "an owner id is 2 to 31 lower-case letters, digits and dashes, such as traffic; it starts its layers' ids",
        ));
    }
    let name = check_name(b.name.as_deref().unwrap_or_default())?;
    let project = project_id(&s, b.project.as_deref().unwrap_or_default()).await?;
    let done = sqlx::query(
        "INSERT INTO maps.owners (id, name, project_id) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
    )
    .bind(&id)
    .bind(&name)
    .bind(project)
    .execute(&s.db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(Error::conflict(format!("there is already an owner {id}")));
    }
    s.owners.load(&s.db).await?;
    Ok((
        StatusCode::CREATED,
        Json(
            json!({"owner": {"id": id, "name": name, "project": b.project.filter(|p| !p.is_empty())}}),
        ),
    ))
}

async fn update_owner(
    State(s): State<MapsState>,
    Path(id): Path<String>,
    Json(b): Json<OwnerBody>,
) -> Result<Json<Value>> {
    let name = b.name.as_deref().map(check_name).transpose()?;
    let project = match &b.project {
        Some(p) => Some(project_id(&s, p).await?),
        None => None,
    };
    let done = sqlx::query(
        "UPDATE maps.owners SET name = coalesce($2, name),
                project_id = CASE WHEN $3 THEN $4 ELSE project_id END
          WHERE id = $1",
    )
    .bind(&id)
    .bind(name)
    .bind(project.is_some())
    .bind(project.flatten())
    .execute(&s.db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found(format!("owner {id}")));
    }
    s.owners.load(&s.db).await?;
    // Layer and key rows carry their owner's name.
    s.registry.load(&s.db).await?;
    s.keys.load(&s.db).await?;
    let o = s
        .owners
        .all()
        .into_iter()
        .find(|o| o.id == id)
        .ok_or_else(|| Error::not_found(format!("owner {id}")))?;
    Ok(Json(
        json!({"owner": {"id": o.id, "name": o.name, "project": o.project}}),
    ))
}

async fn layers(State(s): State<MapsState>) -> Result<Json<Value>> {
    let counts = s.counts().await?;
    let empty = BTreeMap::new();
    let out: Vec<Value> = s
        .registry
        .all()
        .iter()
        .map(|l| {
            let c = counts.get(&l.id).unwrap_or(&empty);
            let mut v = serde_json::to_value(&**l).unwrap_or_default();
            v["counts"] = json!(c);
            v["things"] = json!(c.values().sum::<i64>());
            v
        })
        .collect();
    Ok(Json(json!({"layers": out})))
}

async fn update_layer(
    State(s): State<MapsState>,
    Path(id): Path<String>,
    Json(p): Json<Patch>,
) -> Result<Json<Value>> {
    let l = s.update_layer(&id, p).await?;
    Ok(Json(json!({"layer": *l})))
}

/// Seeds the signalised junctions from the map data's `lights.json`. Things a product placed
/// are never touched; this replaces only the platform's own layer.
async fn seed(
    State(s): State<MapsState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<String>,
) -> Result<Json<Value>> {
    if id != SIGNALS_LAYER {
        return Err(Error::invalid(format!("only {SIGNALS_LAYER} is seeded")));
    }
    let v = s
        .data
        .current()
        .await
        .map_err(|e| Error::conflict(format!("no map data to seed from: {e}")))?;
    let path = v
        .path("lights.json")
        .ok_or_else(|| Error::not_found("lights.json"))?;
    let bytes = tokio::fs::read(&path)
        .await
        .map_err(|_| Error::conflict("this map data version has no lights.json"))?;
    let lights = crate::seed::read_lights(&bytes).map_err(Error::invalid)?;
    let junctions = crate::seed::junctions(&lights, OffsetDateTime::now_utc());
    let res = s.sync(&operator(&p), SIGNALS_LAYER, &junctions).await?;
    Ok(Json(
        json!({"lights": lights.len(), "junctions": junctions.len(), "result": res}),
    ))
}

/// Operators change only the platform's own layers' things (the signals); a product's layers
/// are its own server key's.
async fn put_feature(
    State(s): State<MapsState>,
    Extension(p): Extension<Principal>,
    Path((layer, id)): Path<(String, String)>,
    Json(input): Json<In>,
) -> Result<Json<Value>> {
    let state = s.put(&operator(&p), &layer, &id, &input).await?;
    Ok(Json(json!({"result": state.as_str()})))
}

async fn delete_feature(
    State(s): State<MapsState>,
    Extension(p): Extension<Principal>,
    Path((layer, id)): Path<(String, String)>,
) -> Result<StatusCode> {
    if !s.delete(&operator(&p), &layer, &id).await? {
        return Err(Error::not_found(format!("thing {id} in {layer}")));
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn features(
    State(s): State<MapsState>,
    Extension(p): Extension<Principal>,
    Query(q): Query<Vec<(String, String)>>,
) -> Result<Json<Value>> {
    let q = crate::api::feature_query(&q)?;
    let fs = s.features(&operator(&p), q).await?;
    Ok(Json(json!({"type": "FeatureCollection", "features": fs})))
}

async fn feature(
    State(s): State<MapsState>,
    Path((layer, id)): Path<(String, String)>,
) -> Result<Json<Value>> {
    let (f, history) = s.one(&layer, &id).await?;
    Ok(Json(json!({"feature": f, "history": history})))
}

async fn list_keys(State(s): State<MapsState>) -> Result<Json<Value>> {
    let now = OffsetDateTime::now_utc();
    let out: Vec<Value> = keys::all_keys(&s.db)
        .await?
        .into_iter()
        .map(|k| {
            let mut v = serde_json::to_value(&k).unwrap_or_default();
            v["working"] = json!(k.working(now));
            v
        })
        .collect();
    Ok(Json(json!({"keys": out})))
}

#[derive(Deserialize)]
struct KeyBody {
    owner: Option<String>,
    name: Option<String>,
    kind: Option<Kind>,
    origins: Option<Vec<String>>,
    allow_no_origin: Option<bool>,
    rpm: Option<i32>,
}

fn check_origins(kind: Kind, origins: &[String]) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for o in origins {
        let o = o.trim().trim_end_matches('/');
        if o.is_empty() {
            continue;
        }
        let wildcard = o.replacen("://*.", "://x.", 1);
        if o != "*" && keys::normalise_origin(&wildcard).is_empty() {
            return Err(Error::invalid(format!(
                "{o:?} is not a site: write it as https://app.example.com or https://*.example.com"
            )));
        }
        out.push(o.to_ascii_lowercase());
    }
    if kind == Kind::Server && !out.is_empty() {
        return Err(Error::invalid(
            "a server key is used from servers, so it names no sites",
        ));
    }
    Ok(out)
}

fn check_rpm(rpm: i32) -> Result<i32> {
    if !(1..=1_000_000).contains(&rpm) {
        return Err(Error::invalid(
            "requests a minute are between 1 and 1,000,000",
        ));
    }
    Ok(rpm)
}

fn default_rpm(kind: Kind) -> i32 {
    match kind {
        Kind::Server => 6000,
        Kind::Browser => 3000,
        Kind::Public => 1200,
    }
}

async fn key_by_id(s: &MapsState, id: Uuid) -> Result<keys::Key> {
    keys::all_keys(&s.db)
        .await?
        .into_iter()
        .find(|k| k.id == id)
        .ok_or_else(|| Error::not_found(format!("key {id}")))
}

/// A new key. Its secret is shown in this answer only.
async fn create_key(
    State(s): State<MapsState>,
    Extension(p): Extension<Principal>,
    Json(b): Json<KeyBody>,
) -> Result<(StatusCode, Json<Value>)> {
    let owner = b.owner.unwrap_or_default();
    if s.owners.all().iter().all(|o| o.id != owner) {
        return Err(Error::not_found(format!("owner {owner:?}")));
    }
    let kind = b
        .kind
        .ok_or_else(|| Error::invalid("kind is server, browser or public"))?;
    let name = check_name(b.name.as_deref().unwrap_or_default())?;
    let origins = check_origins(kind, b.origins.as_deref().unwrap_or_default())?;
    let rpm = check_rpm(b.rpm.unwrap_or(default_rpm(kind)))?;
    let (secret, prefix) = keys::new_secret(kind)?;
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO maps.keys (owner, name, kind, prefix, hash, origins, allow_no_origin, rpm, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) RETURNING id",
    )
    .bind(&owner)
    .bind(&name)
    .bind(kind.as_str())
    .bind(&prefix)
    .bind(keys::hash(&secret))
    .bind(&origins)
    .bind(b.allow_no_origin.unwrap_or(false) && kind != Kind::Server)
    .bind(rpm)
    .bind(p.actor())
    .fetch_one(&s.db)
    .await?;
    s.keys.load(&s.db).await?;
    let key = key_by_id(&s, id).await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({"key": key, "secret": secret})),
    ))
}

async fn update_key(
    State(s): State<MapsState>,
    Path(id): Path<Uuid>,
    Json(b): Json<KeyBody>,
) -> Result<Json<Value>> {
    let k = key_by_id(&s, id).await?;
    let name = b.name.as_deref().map(check_name).transpose()?;
    let origins = b
        .origins
        .as_deref()
        .map(|o| check_origins(k.kind, o))
        .transpose()?;
    let rpm = b.rpm.map(check_rpm).transpose()?;
    sqlx::query(
        "UPDATE maps.keys SET name = coalesce($2, name), origins = coalesce($3, origins),
                allow_no_origin = coalesce($4, allow_no_origin) AND kind <> 'server',
                rpm = coalesce($5, rpm)
          WHERE id = $1",
    )
    .bind(id)
    .bind(name)
    .bind(origins)
    .bind(b.allow_no_origin)
    .bind(rpm)
    .execute(&s.db)
    .await?;
    s.keys.load(&s.db).await?;
    Ok(Json(json!({"key": key_by_id(&s, id).await?})))
}

/// A new secret for the same key settings; the old one keeps working for 24 hours, so a
/// product can be updated without a gap.
async fn rotate_key(
    State(s): State<MapsState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<Uuid>,
) -> Result<(StatusCode, Json<Value>)> {
    let old = key_by_id(&s, id).await?;
    let now = OffsetDateTime::now_utc();
    if !old.working(now) {
        return Err(Error::conflict(
            "this key has stopped; make a new one instead",
        ));
    }
    let (secret, prefix) = keys::new_secret(old.kind)?;
    let grace = now + time::Duration::hours(24);
    let mut tx = s.db.begin().await?;
    let new_id: Uuid = sqlx::query_scalar(
        "INSERT INTO maps.keys (owner, name, kind, prefix, hash, origins, allow_no_origin, rpm, created_by)
         SELECT owner, name, kind, $2, $3, origins, allow_no_origin, rpm, $4 FROM maps.keys WHERE id = $1
         RETURNING id",
    )
    .bind(id)
    .bind(&prefix)
    .bind(keys::hash(&secret))
    .bind(p.actor())
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query("UPDATE maps.keys SET stops_at = least(coalesce(stops_at, $2), $2) WHERE id = $1")
        .bind(id)
        .bind(grace)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    s.keys.load(&s.db).await?;
    Ok((
        StatusCode::CREATED,
        Json(
            json!({"key": key_by_id(&s, new_id).await?, "secret": secret, "old_stops_at": grace
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap_or_default()}),
        ),
    ))
}

async fn revoke_key(State(s): State<MapsState>, Path(id): Path<Uuid>) -> Result<Json<Value>> {
    key_by_id(&s, id).await?;
    sqlx::query(
        "UPDATE maps.keys SET stops_at = least(coalesce(stops_at, now()), now()) WHERE id = $1",
    )
    .bind(id)
    .execute(&s.db)
    .await?;
    s.keys.load(&s.db).await?;
    Ok(Json(json!({"key": key_by_id(&s, id).await?})))
}

/// Map data versions: on this server, in blob storage, and a switch in progress.
async fn data_versions(State(s): State<MapsState>) -> Result<Json<Value>> {
    Ok(Json(
        serde_json::to_value(s.versions().await?).unwrap_or_default(),
    ))
}

/// Start using a version (fetched first unless it is on this server already); `GET
/// /v1/maps/data` follows it.
async fn use_version(
    State(s): State<MapsState>,
    Path(version): Path<String>,
) -> Result<(StatusCode, Json<Value>)> {
    let started = s.use_version(&version).await?;
    Ok((StatusCode::ACCEPTED, Json(json!({"switching": started}))))
}

#[derive(Deserialize)]
struct UsageQuery {
    days: Option<i32>,
}

/// Requests per key and day, by what they were for.
async fn usage(State(s): State<MapsState>, Query(q): Query<UsageQuery>) -> Result<Json<Value>> {
    // Recent requests too, not only those up to the last minute's flush.
    s.usage.flush(&s.db).await?;
    let days = q.days.unwrap_or(30).clamp(1, 400);
    let rows: Vec<(Uuid, time::Date, String, i64, i64, i64)> = sqlx::query_as(
        "SELECT key_id, day, class, count, errors, limited FROM maps.usage_daily
          WHERE day > current_date - $1 ORDER BY day, key_id, class",
    )
    .bind(days)
    .fetch_all(&s.db)
    .await?;
    let out: Vec<Value> = rows
        .into_iter()
        .map(|(key, day, class, count, errors, limited)| {
            json!({"key": key, "day": day.to_string(), "class": class,
                   "count": count, "errors": errors, "limited": limited})
        })
        .collect();
    Ok(Json(json!({"days": days, "usage": out})))
}
