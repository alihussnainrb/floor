//! Devices on a map: where each device is, the trail of those that move, and geofences.
//!
//! A device type says how its devices get a position: they report it in telemetry (two of the
//! type's fields), each one is placed by hand, or they have none. Reported positions are read
//! as telemetry is written; each device's newest is kept, and a trail point whenever it moved
//! far enough.
//!
//! A geofence is a polygon or a circle. Floor keeps which side of each geofence every device
//! is on. A device counts as crossed once it has been on the new side for the geofence's dwell
//! (so one GPS fix that jumps the edge doesn't count); each crossing is kept, and every position
//! hands the rules engine a reading of `geofence.<name>`: 1 inside, 0 outside.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use floor::api::{
    Basemap, Crossing, Geofence, GeofenceInput, GeofenceRule, GeofenceShape, MapDevice,
    MapSettings, MapTheme, MapType, MapView, PositionSource, ProjectMap, SetPosition, TrailPoint,
    TypePosition, TypePositionDetail,
};
use floor_core::{Error, Result, projects};
use serde_json::Value;
use sqlx::PgPool;
use sqlx::types::Json;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::telemetry::Reading;

const CACHE_FOR: Duration = Duration::from_secs(30);
const CROSSINGS_KEEP_DAYS: i32 = 90;
/// The rules engine's name for a device's side of a geofence.
pub const FIELD_PREFIX: &str = "geofence.";

#[derive(Clone)]
struct Fence {
    id: Uuid,
    name: String,
    dwell_secs: i32,
}

#[derive(Default)]
struct ProjectGeo {
    types: HashMap<String, TypePosition>,
    fences: Vec<Fence>,
}

type Cached = (Instant, Arc<ProjectGeo>);

/// A reported position: the reading, latitude, longitude, accuracy, heading and speed, and the
/// type's distance between trail points.
type Fix<'a> = (&'a Reading, f64, f64, [Option<f64>; 3], i32);

type DeviceRow = (
    Uuid,
    Uuid,
    String,
    String,
    Json<serde_json::Map<String, Value>>,
);

/// Positions and geofences; cheap to clone, held by the telemetry pipeline.
#[derive(Clone)]
pub struct Geo {
    db: PgPool,
    cache: Arc<Mutex<HashMap<Uuid, Cached>>>,
}

/// A device that has a new position, with what a reading of it needs.
struct Placed {
    project_id: Uuid,
    project: String,
    device_id: Uuid,
    hardware_id: String,
    kind: String,
    labels: serde_json::Map<String, Value>,
    ts: OffsetDateTime,
    /// Crossings count at once (a device placed by hand doesn't wander).
    now: bool,
}

fn source_text(s: PositionSource) -> &'static str {
    match s {
        PositionSource::Reported => "reported",
        PositionSource::Set => "set",
        PositionSource::None => "none",
    }
}

fn source_of(s: &str) -> PositionSource {
    match s {
        "reported" => PositionSource::Reported,
        "set" => PositionSource::Set,
        _ => PositionSource::None,
    }
}

fn valid_point(lat: f64, lon: f64) -> bool {
    lat.is_finite()
        && lon.is_finite()
        && (-90.0..=90.0).contains(&lat)
        && (-180.0..=180.0).contains(&lon)
}

type TypeRow = (
    String,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    i32,
    i32,
);

fn type_position(r: TypeRow) -> (String, TypePosition) {
    (
        r.0,
        TypePosition {
            source: source_of(&r.1),
            lat: r.2,
            lon: r.3,
            accuracy: r.4,
            heading: r.5,
            speed: r.6,
            keep_days: r.7,
            min_move_m: r.8,
        },
    )
}

const TYPE_SELECT: &str =
    "SELECT kind, source, lat_field, lon_field, accuracy_field, heading_field,
        speed_field, keep_days, min_move_m FROM geo.type_positions";

impl Geo {
    pub fn new(db: PgPool) -> Self {
        Self {
            db,
            cache: Arc::default(),
        }
    }

    /// Read a project's settings again (after they changed).
    pub fn forget(&self, project_id: Uuid) {
        self.cache.lock().expect("geo lock").remove(&project_id);
    }

    async fn project(&self, project_id: Uuid) -> Result<Arc<ProjectGeo>> {
        if let Some((at, p)) = self.cache.lock().expect("geo lock").get(&project_id)
            && at.elapsed() < CACHE_FOR
        {
            return Ok(p.clone());
        }
        let types: Vec<TypeRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "{TYPE_SELECT} WHERE project_id = $1"
        )))
        .bind(project_id)
        .fetch_all(&self.db)
        .await?;
        let fences: Vec<(Uuid, String, i32)> =
            sqlx::query_as("SELECT id, name, dwell_secs FROM geo.geofences WHERE project_id = $1")
                .bind(project_id)
                .fetch_all(&self.db)
                .await?;
        let p = Arc::new(ProjectGeo {
            types: types.into_iter().map(type_position).collect(),
            fences: fences
                .into_iter()
                .map(|(id, name, dwell_secs)| Fence {
                    id,
                    name,
                    dwell_secs,
                })
                .collect(),
        });
        self.cache
            .lock()
            .expect("geo lock")
            .insert(project_id, (Instant::now(), p.clone()));
        Ok(p)
    }

    /// Positions in what telemetry just brought: store them and the trail, move devices across
    /// geofences, and return a reading of each geofence side for the rules engine.
    pub async fn on_readings(&self, readings: &[Reading]) -> Result<Vec<Reading>> {
        // The newest position per device in this batch.
        let mut newest: HashMap<Uuid, Fix<'_>> = HashMap::new();
        for r in readings {
            let p = self.project(r.project_id).await?;
            let Some(t) = p.types.get(&r.kind) else {
                continue;
            };
            if t.source != PositionSource::Reported {
                continue;
            }
            let get = |f: &Option<String>| {
                f.as_ref()
                    .and_then(|f| r.values.iter().find(|(n, _)| n == f).map(|(_, v)| *v))
            };
            let (Some(lat), Some(lon)) = (get(&t.lat), get(&t.lon)) else {
                continue;
            };
            // 0, 0 is where a GPS without a fix says it is.
            if !valid_point(lat, lon) || (lat == 0.0 && lon == 0.0) {
                continue;
            }
            let extra = [get(&t.accuracy), get(&t.heading), get(&t.speed)];
            if newest.get(&r.device_id).is_none_or(|(o, ..)| o.ts <= r.ts) {
                newest.insert(r.device_id, (r, lat, lon, extra, t.min_move_m));
            }
        }
        if newest.is_empty() {
            return Ok(Vec::new());
        }
        let mut cols = (
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
        );
        for (id, (r, lat, lon, [acc, hdg, spd], min_move)) in &newest {
            cols.0.push(*id);
            cols.1.push(r.project_id);
            cols.2.push(*lat);
            cols.3.push(*lon);
            cols.4.push(acc.map(|v| v as f32));
            cols.5.push(hdg.map(|v| v as f32));
            cols.6.push(spd.map(|v| v as f32));
            cols.7.push(r.ts);
            cols.8.push(*min_move);
        }
        sqlx::query(
            "INSERT INTO geo.positions (device_id, project_id, at, accuracy_m, heading, speed_kmh, source, ts)
             SELECT u.id, u.project, ST_SetSRID(ST_MakePoint(u.lon, u.lat), 4326)::geography,
                    u.acc, u.hdg, u.spd, 'reported', u.ts
             FROM unnest($1::uuid[], $2::uuid[], $3::float8[], $4::float8[], $5::real[], $6::real[],
                         $7::real[], $8::timestamptz[])
                  AS u(id, project, lat, lon, acc, hdg, spd, ts)
             ON CONFLICT (device_id) DO UPDATE SET at = excluded.at, accuracy_m = excluded.accuracy_m,
                 heading = excluded.heading, speed_kmh = excluded.speed_kmh, source = 'reported',
                 ts = excluded.ts, set_by = NULL
             WHERE geo.positions.ts <= excluded.ts OR geo.positions.source = 'set'",
        )
        .bind(&cols.0)
        .bind(&cols.1)
        .bind(&cols.2)
        .bind(&cols.3)
        .bind(&cols.4)
        .bind(&cols.5)
        .bind(&cols.6)
        .bind(&cols.7)
        .execute(&self.db)
        .await?;
        // A trail point once the device moved at least the type's distance from its last one.
        sqlx::query(
            "INSERT INTO geo.trail (device_id, project_id, ts, at, speed_kmh)
             SELECT u.id, u.project, u.ts, u.pt, u.spd
             FROM (SELECT id, project, ts, spd, min_move,
                          ST_SetSRID(ST_MakePoint(lon, lat), 4326)::geography AS pt
                   FROM unnest($1::uuid[], $2::uuid[], $3::float8[], $4::float8[], $5::real[],
                               $6::timestamptz[], $7::int[])
                        AS x(id, project, lat, lon, spd, ts, min_move)) u
             WHERE NOT EXISTS (
                 SELECT 1 FROM (SELECT at, ts FROM geo.trail t WHERE t.device_id = u.id
                                ORDER BY t.ts DESC LIMIT 1) l
                 WHERE l.ts >= u.ts OR ST_DWithin(l.at, u.pt, u.min_move))
             ON CONFLICT DO NOTHING",
        )
        .bind(&cols.0)
        .bind(&cols.1)
        .bind(&cols.2)
        .bind(&cols.3)
        .bind(&cols.6)
        .bind(&cols.7)
        .bind(&cols.8)
        .execute(&self.db)
        .await?;
        let placed: Vec<Placed> = newest
            .values()
            .map(|(r, ..)| Placed {
                project_id: r.project_id,
                project: r.project.clone(),
                device_id: r.device_id,
                hardware_id: r.hardware_id.clone(),
                kind: r.kind.clone(),
                labels: r.labels.clone(),
                ts: r.ts,
                now: false,
            })
            .collect();
        self.cross(placed).await
    }

    /// Move devices across the geofences their new positions put them on the other side of.
    async fn cross(&self, placed: Vec<Placed>) -> Result<Vec<Reading>> {
        let mut by_project: HashMap<Uuid, Arc<ProjectGeo>> = HashMap::new();
        for p in &placed {
            if let std::collections::hash_map::Entry::Vacant(e) = by_project.entry(p.project_id) {
                e.insert(self.project(p.project_id).await?);
            }
        }
        if by_project.values().all(|p| p.fences.is_empty()) {
            return Ok(Vec::new());
        }
        let ids: Vec<Uuid> = placed.iter().map(|p| p.device_id).collect();
        // Which side of each of its project's geofences each device's position is on.
        let observed: Vec<(Uuid, Uuid, bool)> = sqlx::query_as(
            "SELECT g.id, p.device_id, ST_Covers(g.area, p.at)
             FROM geo.positions p JOIN devices.devices d ON d.id = p.device_id
             JOIN geo.geofences g ON g.project_id = p.project_id
                  AND (g.device_type IS NULL OR g.device_type = d.kind)
             WHERE p.device_id = ANY($1)",
        )
        .bind(&ids)
        .fetch_all(&self.db)
        .await?;
        let known: Vec<(Uuid, Uuid, bool, OffsetDateTime, Option<OffsetDateTime>)> =
            sqlx::query_as(
                "SELECT geofence_id, device_id, inside, since, pending_since FROM geo.sides
                 WHERE device_id = ANY($1)",
            )
            .bind(&ids)
            .fetch_all(&self.db)
            .await?;
        let known: HashMap<(Uuid, Uuid), (bool, OffsetDateTime, Option<OffsetDateTime>)> = known
            .into_iter()
            .map(|(g, d, i, s, p)| ((g, d), (i, s, p)))
            .collect();
        let devices: HashMap<Uuid, &Placed> = placed.iter().map(|p| (p.device_id, p)).collect();
        let fences: HashMap<Uuid, &Fence> = by_project
            .values()
            .flat_map(|p| p.fences.iter())
            .map(|f| (f.id, f))
            .collect();

        let mut sides = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let mut crossed = (
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
        );
        let mut values: HashMap<Uuid, Vec<(String, f64)>> = HashMap::new();
        for (g, d, inside_now) in observed {
            let (Some(fence), Some(dev)) = (fences.get(&g), devices.get(&d)) else {
                continue;
            };
            let ts = dev.ts;
            let (inside, since, pending) = match known.get(&(g, d)) {
                // First seen: where it is, without a crossing.
                None => (inside_now, ts, None),
                Some(&(inside, since, _)) if inside == inside_now => (inside, since, None),
                Some(&(inside, since, pending)) => {
                    let from = pending.unwrap_or(ts).min(ts);
                    if dev.now || (ts - from).whole_seconds() >= i64::from(fence.dwell_secs) {
                        crossed.0.push(dev.project_id);
                        crossed.1.push(g);
                        crossed.2.push(d);
                        crossed.3.push(dev.hardware_id.clone());
                        crossed.4.push(inside_now);
                        crossed.5.push(from);
                        (inside_now, from, None)
                    } else {
                        (inside, since, Some(from))
                    }
                }
            };
            sides.0.push(g);
            sides.1.push(d);
            sides.2.push(inside);
            sides.3.push(since);
            sides.4.push(pending);
            values.entry(d).or_default().push((
                format!("{FIELD_PREFIX}{}", fence.name),
                if inside { 1.0 } else { 0.0 },
            ));
        }
        if !sides.0.is_empty() {
            sqlx::query(
                "INSERT INTO geo.sides (geofence_id, device_id, inside, since, pending_since)
                 SELECT * FROM unnest($1::uuid[], $2::uuid[], $3::bool[], $4::timestamptz[],
                                      $5::timestamptz[])
                 ON CONFLICT (geofence_id, device_id) DO UPDATE SET inside = excluded.inside,
                     since = excluded.since, pending_since = excluded.pending_since",
            )
            .bind(&sides.0)
            .bind(&sides.1)
            .bind(&sides.2)
            .bind(&sides.3)
            .bind(&sides.4)
            .execute(&self.db)
            .await?;
        }
        if !crossed.0.is_empty() {
            sqlx::query(
                "INSERT INTO geo.crossings (project_id, geofence_id, device_id, hardware_id, arrived, at)
                 SELECT * FROM unnest($1::uuid[], $2::uuid[], $3::uuid[], $4::text[], $5::bool[],
                                      $6::timestamptz[])",
            )
            .bind(&crossed.0)
            .bind(&crossed.1)
            .bind(&crossed.2)
            .bind(&crossed.3)
            .bind(&crossed.4)
            .bind(&crossed.5)
            .execute(&self.db)
            .await?;
        }
        Ok(values
            .into_iter()
            .filter_map(|(d, values)| {
                let p = devices.get(&d)?;
                Some(Reading {
                    project_id: p.project_id,
                    project: p.project.clone(),
                    device_id: p.device_id,
                    hardware_id: p.hardware_id.clone(),
                    kind: p.kind.clone(),
                    labels: p.labels.clone(),
                    ts: p.ts,
                    values,
                    message: Value::Null,
                })
            })
            .collect())
    }

    /// Place a device by hand; returns the geofence readings for the rules engine.
    pub async fn set_position(
        &self,
        slug: &str,
        device: &str,
        at: SetPosition,
        actor: &str,
    ) -> Result<Vec<Reading>> {
        if !valid_point(at.lat, at.lon) {
            return Err(Error::invalid(
                "latitude is -90 to 90 and longitude -180 to 180",
            ));
        }
        let d = device_in(&self.db, slug, device).await?;
        let p = self.project(d.project_id).await?;
        if p.types.get(&d.kind).map(|t| t.source) == Some(PositionSource::Reported) {
            return Err(Error::conflict(format!(
                "devices of type {} report their own position",
                d.kind
            )));
        }
        let now = OffsetDateTime::now_utc();
        sqlx::query(
            "INSERT INTO geo.positions (device_id, project_id, at, source, ts, set_by)
             VALUES ($1, $2, ST_SetSRID(ST_MakePoint($4, $3), 4326)::geography, 'set', $5, $6)
             ON CONFLICT (device_id) DO UPDATE SET at = excluded.at, accuracy_m = NULL,
                 heading = NULL, speed_kmh = NULL, source = 'set', ts = excluded.ts,
                 set_by = excluded.set_by",
        )
        .bind(d.id)
        .bind(d.project_id)
        .bind(at.lat)
        .bind(at.lon)
        .bind(now)
        .bind(actor)
        .execute(&self.db)
        .await?;
        self.cross(vec![Placed {
            project_id: d.project_id,
            project: slug.to_owned(),
            device_id: d.id,
            hardware_id: d.hardware_id,
            kind: d.kind,
            labels: d.labels,
            ts: now,
            now: true,
        }])
        .await
    }

    /// Take a device off the map (its trail stays until it ages out).
    pub async fn clear_position(&self, slug: &str, device: &str) -> Result<()> {
        let d = device_in(&self.db, slug, device).await?;
        sqlx::query("DELETE FROM geo.positions WHERE device_id = $1")
            .bind(d.id)
            .execute(&self.db)
            .await?;
        sqlx::query("DELETE FROM geo.sides WHERE device_id = $1")
            .bind(d.id)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    pub async fn type_position(&self, slug: &str, kind: &str) -> Result<TypePositionDetail> {
        let project = projects::id_for_slug(&self.db, slug).await?;
        let def = crate::types::definition(&self.db, slug, kind).await?;
        let row: Option<TypeRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "{TYPE_SELECT} WHERE project_id = $1 AND kind = $2"
        )))
        .bind(project)
        .bind(kind)
        .fetch_optional(&self.db)
        .await?;
        let saved = row.is_some();
        let position = match row {
            Some(r) => type_position(r).1,
            None => match suggest(
                &def.telemetry
                    .iter()
                    .map(|f| f.name.as_str())
                    .collect::<Vec<_>>(),
            ) {
                Some((lat, lon)) => TypePosition {
                    source: PositionSource::Reported,
                    lat: Some(lat),
                    lon: Some(lon),
                    ..TypePosition::default()
                },
                None => TypePosition::default(),
            },
        };
        let (devices, placed, reported_1h): (i64, i64, i64) = sqlx::query_as(
            "SELECT count(*), count(p.device_id),
                    count(*) FILTER (WHERE p.source = 'reported' AND p.ts > now() - interval '1 hour')
             FROM devices.devices d LEFT JOIN geo.positions p ON p.device_id = d.id
             WHERE d.project_id = $1 AND d.kind = $2 AND d.status = 'active'",
        )
        .bind(project)
        .bind(kind)
        .fetch_one(&self.db)
        .await?;
        let stalest: Option<(String, OffsetDateTime)> = sqlx::query_as(
            "SELECT d.hardware_id, p.ts FROM geo.positions p JOIN devices.devices d ON d.id = p.device_id
             WHERE d.project_id = $1 AND d.kind = $2 AND d.status = 'active' AND p.source = 'reported'
             ORDER BY p.ts LIMIT 1",
        )
        .bind(project)
        .bind(kind)
        .fetch_optional(&self.db)
        .await?;
        Ok(TypePositionDetail {
            position,
            saved,
            devices,
            placed,
            reported_1h,
            stalest: stalest.map(|(hw, ts)| (hw, ts.unix_timestamp())),
        })
    }

    pub async fn put_type_position(
        &self,
        slug: &str,
        kind: &str,
        t: TypePosition,
        actor: &str,
    ) -> Result<TypePositionDetail> {
        let project = projects::id_for_slug(&self.db, slug).await?;
        let def = crate::types::definition(&self.db, slug, kind).await?;
        if !(1..=365).contains(&t.keep_days) {
            return Err(Error::invalid("the trail is kept 1 to 365 days"));
        }
        if !(0..=1000).contains(&t.min_move_m) {
            return Err(Error::invalid(
                "the distance between trail points is 0 to 1000 m",
            ));
        }
        let fields = [&t.lat, &t.lon, &t.accuracy, &t.heading, &t.speed];
        if t.source == PositionSource::Reported {
            if t.lat.is_none() || t.lon.is_none() {
                return Err(Error::invalid(
                    "pick the fields with the latitude and the longitude",
                ));
            }
            for f in fields.iter().copied().flatten() {
                if !def.telemetry.iter().any(|x| &x.name == f) {
                    return Err(Error::invalid(format!("{kind} has no telemetry field {f}")));
                }
            }
        }
        let keep = |f: &Option<String>| {
            if t.source == PositionSource::Reported {
                f.clone()
            } else {
                None
            }
        };
        sqlx::query(
            "INSERT INTO geo.type_positions (project_id, kind, source, lat_field, lon_field,
                 accuracy_field, heading_field, speed_field, keep_days, min_move_m, updated_by)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
             ON CONFLICT (project_id, kind) DO UPDATE SET source = excluded.source,
                 lat_field = excluded.lat_field, lon_field = excluded.lon_field,
                 accuracy_field = excluded.accuracy_field, heading_field = excluded.heading_field,
                 speed_field = excluded.speed_field, keep_days = excluded.keep_days,
                 min_move_m = excluded.min_move_m, updated_by = excluded.updated_by,
                 updated_at = now()",
        )
        .bind(project)
        .bind(kind)
        .bind(source_text(t.source))
        .bind(keep(&t.lat))
        .bind(keep(&t.lon))
        .bind(keep(&t.accuracy))
        .bind(keep(&t.heading))
        .bind(keep(&t.speed))
        .bind(t.keep_days)
        .bind(t.min_move_m)
        .bind(actor)
        .execute(&self.db)
        .await?;
        if t.source == PositionSource::None {
            sqlx::query(
                "DELETE FROM geo.positions p USING devices.devices d
                 WHERE d.id = p.device_id AND d.project_id = $1 AND d.kind = $2",
            )
            .bind(project)
            .bind(kind)
            .execute(&self.db)
            .await?;
        }
        self.forget(project);
        self.type_position(slug, kind).await
    }

    /// Everything the project's map draws.
    pub async fn map(&self, slug: &str) -> Result<ProjectMap> {
        let project = projects::id_for_slug(&self.db, slug).await?;
        #[allow(clippy::type_complexity)]
        let rows: Vec<(
            Uuid,
            String,
            String,
            String,
            bool,
            f64,
            f64,
            Option<f32>,
            Option<f32>,
            Option<f32>,
            String,
            OffsetDateTime,
            Vec<String>,
            Vec<String>,
            Option<OffsetDateTime>,
            Option<String>,
        )> = sqlx::query_as(
            "SELECT d.id, d.hardware_id, d.name, d.kind, d.online,
                    ST_Y(p.at::geometry), ST_X(p.at::geometry), p.accuracy_m, p.heading, p.speed_kmh,
                    p.source, p.ts,
                    coalesce((SELECT array_agg(g.name ORDER BY g.name) FROM geo.sides s
                              JOIN geo.geofences g ON g.id = s.geofence_id
                              WHERE s.device_id = d.id AND s.inside), '{}'),
                    coalesce((SELECT array_agg(f.title ORDER BY f.fired_at DESC) FROM rules.firings f
                              WHERE f.device_id = d.id AND f.cleared_at IS NULL), '{}'),
                    d.last_seen_at,
                    CASE jsonb_typeof(d.labels->'site') WHEN 'string' THEN nullif(d.labels->>'site', '') END
             FROM geo.positions p JOIN devices.devices d ON d.id = p.device_id
             WHERE p.project_id = $1 AND d.status = 'active'
             ORDER BY d.hardware_id",
        )
        .bind(project)
        .fetch_all(&self.db)
        .await?;
        let devices = rows
            .into_iter()
            .map(|r| MapDevice {
                id: r.0,
                hardware_id: r.1,
                name: r.2,
                kind: r.3,
                online: r.4,
                alerting: !r.13.is_empty(),
                lat: r.5,
                lon: r.6,
                accuracy_m: r.7,
                heading: r.8,
                speed_kmh: r.9,
                source: source_of(&r.10),
                ts: r.11,
                geofences: r.12,
                alerts: r.13,
                last_seen_at: r.14,
                site: r.15,
            })
            .collect();
        Ok(ProjectMap {
            devices,
            geofences: self.geofences(slug).await?,
            types: self.map_types(project).await?,
            settings: self.settings(slug).await?,
        })
    }

    async fn map_types(&self, project: Uuid) -> Result<Vec<MapType>> {
        let defs = crate::types::definitions(&self.db, project).await?;
        let counts: Vec<(String, i64, i64)> = sqlx::query_as(
            "SELECT d.kind, count(*), count(p.device_id) FROM devices.devices d
             LEFT JOIN geo.positions p ON p.device_id = d.id
             WHERE d.project_id = $1 AND d.status = 'active' GROUP BY d.kind",
        )
        .bind(project)
        .fetch_all(&self.db)
        .await?;
        let counts: HashMap<String, (i64, i64)> =
            counts.into_iter().map(|(k, a, b)| (k, (a, b))).collect();
        let p = self.project(project).await?;
        let mut out: Vec<MapType> = defs
            .into_iter()
            .map(|(slug, def)| {
                let source = p.types.get(&slug).map(|t| t.source).unwrap_or_default();
                let (devices, placed) = counts.get(&slug).copied().unwrap_or((0, 0));
                let suggested = (source == PositionSource::None && !p.types.contains_key(&slug))
                    .then(|| {
                        suggest(
                            &def.telemetry
                                .iter()
                                .map(|f| f.name.as_str())
                                .collect::<Vec<_>>(),
                        )
                    })
                    .flatten();
                MapType {
                    name: def.name,
                    slug,
                    source,
                    devices,
                    placed,
                    suggested,
                }
            })
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }

    /// Where a device has been in the last `hours` (1-168).
    pub async fn trail(&self, slug: &str, device: &str, hours: i32) -> Result<Vec<TrailPoint>> {
        if !(1..=168).contains(&hours) {
            return Err(Error::invalid("a trail covers 1 to 168 hours"));
        }
        let d = device_in(&self.db, slug, device).await?;
        let rows: Vec<(f64, f64, Option<f32>, OffsetDateTime)> = sqlx::query_as(
            "SELECT ST_Y(at::geometry), ST_X(at::geometry), speed_kmh, ts FROM geo.trail
             WHERE device_id = $1 AND ts > now() - make_interval(hours => $2)
             ORDER BY ts LIMIT 5000",
        )
        .bind(d.id)
        .bind(hours)
        .fetch_all(&self.db)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(lat, lon, speed_kmh, ts)| TrailPoint {
                lat,
                lon,
                speed_kmh,
                ts,
            })
            .collect())
    }

    // --- geofences ------------------------------------------------------------------------------

    pub async fn geofences(&self, slug: &str) -> Result<Vec<Geofence>> {
        let project = projects::id_for_slug(&self.db, slug).await?;
        self.fences_where(project, None).await
    }

    pub async fn geofence(&self, slug: &str, name: &str) -> Result<Geofence> {
        let project = projects::id_for_slug(&self.db, slug).await?;
        self.fences_where(project, Some(name))
            .await?
            .pop()
            .ok_or_else(|| Error::not_found(format!("geofence {name}")))
    }

    async fn fences_where(&self, project: Uuid, name: Option<&str>) -> Result<Vec<Geofence>> {
        #[allow(clippy::type_complexity)]
        let rows: Vec<(
            String,
            String,
            String,
            Json<Vec<[f64; 2]>>,
            Option<f32>,
            Option<String>,
            i32,
            f64,
            i64,
            i64,
            String,
            OffsetDateTime,
        )> = sqlx::query_as(
            "SELECT g.name, g.title, g.shape, g.points, g.radius_m, g.device_type, g.dwell_secs,
                    ST_Area(g.area),
                    (SELECT count(*) FROM geo.sides s JOIN devices.devices d ON d.id = s.device_id
                     WHERE s.geofence_id = g.id AND s.inside AND d.status = 'active'),
                    (SELECT count(*) FROM geo.crossings c WHERE c.geofence_id = g.id
                     AND c.at > date_trunc('day', now())),
                    g.updated_by, g.updated_at
             FROM geo.geofences g WHERE g.project_id = $1 AND ($2::text IS NULL OR g.name = $2)
             ORDER BY g.title",
        )
        .bind(project)
        .bind(name)
        .fetch_all(&self.db)
        .await?;
        let rules: Vec<(String, bool, Json<floor::api::RuleDefinition>)> = sqlx::query_as(
            "SELECT name, enabled, definition FROM rules.rules
             WHERE project_id = $1 AND definition -> 'trigger' ->> 'geofence' IS NOT NULL
             ORDER BY name",
        )
        .bind(project)
        .fetch_all(&self.db)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| Geofence {
                rules: rules
                    .iter()
                    .filter(|(_, _, d)| d.0.trigger.geofence.as_deref() == Some(r.0.as_str()))
                    .map(|(n, enabled, d)| GeofenceRule {
                        name: n.clone(),
                        inside: d.0.condition.value != 0.0,
                        for_secs: d.0.condition.for_secs,
                        enabled: *enabled,
                    })
                    .collect(),
                name: r.0,
                title: r.1,
                shape: if r.2 == "circle" {
                    GeofenceShape::Circle
                } else {
                    GeofenceShape::Polygon
                },
                points: r.3.0,
                radius_m: r.4.map(f64::from),
                device_type: r.5,
                dwell_secs: r.6,
                area_m2: r.7,
                inside: r.8,
                crossings_today: r.9,
                updated_by: r.10,
                updated_at: r.11,
            })
            .collect())
    }

    /// Create a geofence, or change one (`name`).
    pub async fn put_geofence(
        &self,
        slug: &str,
        name: Option<&str>,
        g: GeofenceInput,
        actor: &str,
    ) -> Result<Geofence> {
        let project = projects::id_for_slug(&self.db, slug).await?;
        let title = g.title.trim();
        if title.is_empty() || title.chars().count() > 80 {
            return Err(Error::invalid("a geofence's name is 1-80 characters"));
        }
        if !(0..=3600).contains(&g.dwell_secs) {
            return Err(Error::invalid(
                "the wait before a crossing counts is 0 to 3600 s",
            ));
        }
        if g.points.iter().any(|[lon, lat]| !valid_point(*lat, *lon)) {
            return Err(Error::invalid(
                "points are [longitude, latitude] in degrees",
            ));
        }
        let (shape, wkt) = match g.shape {
            GeofenceShape::Polygon => {
                if !(3..=200).contains(&g.points.len()) {
                    return Err(Error::invalid("a polygon has 3 to 200 corners"));
                }
                let mut ring: Vec<String> = g
                    .points
                    .iter()
                    .map(|[lon, lat]| format!("{lon} {lat}"))
                    .collect();
                ring.push(ring[0].clone());
                let wkt = format!("POLYGON(({}))", ring.join(", "));
                let ok: bool = sqlx::query_scalar("SELECT ST_IsValid(ST_GeomFromText($1, 4326))")
                    .bind(&wkt)
                    .fetch_one(&self.db)
                    .await?;
                if !ok {
                    return Err(Error::invalid(
                        "the polygon's edges cross each other; move a corner",
                    ));
                }
                ("polygon", wkt)
            }
            GeofenceShape::Circle => {
                if g.points.len() != 1 {
                    return Err(Error::invalid("a circle has one centre point"));
                }
                if !g.radius_m.is_some_and(|r| (10.0..=100_000.0).contains(&r)) {
                    return Err(Error::invalid("a circle's radius is 10 m to 100 km"));
                }
                let [lon, lat] = g.points[0];
                ("circle", format!("POINT({lon} {lat})"))
            }
        };
        if let Some(t) = &g.device_type {
            crate::types::definition(&self.db, slug, t)
                .await
                .map_err(|_| Error::invalid(format!("there's no device type {t}")))?;
        }
        let radius = (shape == "circle").then(|| g.radius_m.unwrap_or(0.0) as f32);
        let area_sql = if shape == "circle" {
            "ST_Buffer(ST_GeogFromText($6), $7::float8, 'quad_segs=16')"
        } else {
            "ST_GeogFromText($6)"
        };
        let id: Uuid = match name {
            None => {
                let base = match &g.name {
                    Some(n) => {
                        check_name(n)?;
                        n.clone()
                    }
                    None => slugify(title),
                };
                let mut n = base.clone();
                let mut i = 2;
                loop {
                    let taken: bool = sqlx::query_scalar(
                        "SELECT EXISTS (SELECT 1 FROM geo.geofences WHERE project_id = $1 AND name = $2)",
                    )
                    .bind(project)
                    .bind(&n)
                    .fetch_one(&self.db)
                    .await?;
                    if !taken {
                        break;
                    }
                    if g.name.is_some() {
                        return Err(Error::conflict(format!("there's already a geofence {n}")));
                    }
                    n = format!("{}-{i}", base.chars().take(35).collect::<String>());
                    i += 1;
                }
                sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
                    "INSERT INTO geo.geofences (project_id, name, title, shape, points, radius_m, area,
                                                device_type, dwell_secs, updated_by)
                     VALUES ($1, $2, $3, $4, $5, $8, {area_sql}::geography, $9, $10, $11)
                     RETURNING id"
                )))
                .bind(project)
                .bind(&n)
                .bind(title)
                .bind(shape)
                .bind(Json(&g.points))
                .bind(&wkt)
                .bind(g.radius_m.unwrap_or(0.0))
                .bind(radius)
                .bind(&g.device_type)
                .bind(g.dwell_secs)
                .bind(actor)
                .fetch_one(&self.db)
                .await?
            }
            Some(existing) => sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
                "UPDATE geo.geofences SET title = $3, shape = $4, points = $5, radius_m = $8,
                     area = {area_sql}::geography, device_type = $9, dwell_secs = $10,
                     updated_by = $11, updated_at = now()
                 WHERE project_id = $1 AND name = $2 RETURNING id"
            )))
            .bind(project)
            .bind(existing)
            .bind(title)
            .bind(shape)
            .bind(Json(&g.points))
            .bind(&wkt)
            .bind(g.radius_m.unwrap_or(0.0))
            .bind(radius)
            .bind(&g.device_type)
            .bind(g.dwell_secs)
            .bind(actor)
            .fetch_optional(&self.db)
            .await?
            .ok_or_else(|| Error::not_found(format!("geofence {existing}")))?,
        };
        // Where devices are now, without counting it as crossing (the geofence moved, not them).
        sqlx::query("DELETE FROM geo.sides WHERE geofence_id = $1")
            .bind(id)
            .execute(&self.db)
            .await?;
        sqlx::query(
            "INSERT INTO geo.sides (geofence_id, device_id, inside, since)
             SELECT g.id, p.device_id, ST_Covers(g.area, p.at), now()
             FROM geo.geofences g JOIN geo.positions p ON p.project_id = g.project_id
             JOIN devices.devices d ON d.id = p.device_id
             WHERE g.id = $1 AND (g.device_type IS NULL OR g.device_type = d.kind)",
        )
        .bind(id)
        .execute(&self.db)
        .await?;
        self.forget(project);
        let n: String = sqlx::query_scalar("SELECT name FROM geo.geofences WHERE id = $1")
            .bind(id)
            .fetch_one(&self.db)
            .await?;
        self.geofence(slug, &n).await
    }

    pub async fn delete_geofence(&self, slug: &str, name: &str) -> Result<()> {
        let project = projects::id_for_slug(&self.db, slug).await?;
        let used: Vec<String> = sqlx::query_scalar(
            "SELECT name FROM rules.rules WHERE project_id = $1
             AND definition -> 'trigger' ->> 'geofence' = $2 ORDER BY name",
        )
        .bind(project)
        .bind(name)
        .fetch_all(&self.db)
        .await?;
        if !used.is_empty() {
            return Err(Error::conflict(format!(
                "rules use it: {}; change or delete them first",
                used.join(", ")
            )));
        }
        let gone = sqlx::query("DELETE FROM geo.geofences WHERE project_id = $1 AND name = $2")
            .bind(project)
            .bind(name)
            .execute(&self.db)
            .await?
            .rows_affected();
        if gone == 0 {
            return Err(Error::not_found(format!("geofence {name}")));
        }
        self.forget(project);
        Ok(())
    }

    /// The newest crossings, of one geofence or all.
    pub async fn crossings(
        &self,
        slug: &str,
        geofence: Option<&str>,
        limit: i64,
    ) -> Result<Vec<Crossing>> {
        let project = projects::id_for_slug(&self.db, slug).await?;
        let rows: Vec<(String, String, String, bool, OffsetDateTime)> = sqlx::query_as(
            "SELECT g.name, g.title, c.hardware_id, c.arrived, c.at
             FROM geo.crossings c JOIN geo.geofences g ON g.id = c.geofence_id
             WHERE c.project_id = $1 AND ($2::text IS NULL OR g.name = $2)
             ORDER BY c.at DESC LIMIT $3",
        )
        .bind(project)
        .bind(geofence)
        .bind(limit.clamp(1, 500))
        .fetch_all(&self.db)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(geofence, geofence_title, device, arrived, at)| Crossing {
                geofence,
                geofence_title,
                device,
                arrived,
                at,
            })
            .collect())
    }

    // --- the basemap ----------------------------------------------------------------------------

    pub async fn settings(&self, slug: &str) -> Result<MapSettings> {
        let project = projects::id_for_slug(&self.db, slug).await?;
        #[allow(clippy::type_complexity)]
        let row: Option<(
            String,
            Option<String>,
            Option<String>,
            String,
            Option<Json<MapView>>,
            String,
        )> = sqlx::query_as(
            "SELECT basemap, style_url, style_key, theme, start_view, units
                 FROM geo.map_settings WHERE project_id = $1",
        )
        .bind(project)
        .fetch_optional(&self.db)
        .await?;
        Ok(match row {
            None => MapSettings {
                units: "km".to_owned(),
                ..MapSettings::default()
            },
            Some((basemap, style_url, style_key, theme, start_view, units)) => MapSettings {
                basemap: if basemap == "style" {
                    Basemap::Style
                } else {
                    Basemap::Openfreemap
                },
                style_url,
                style_key,
                theme: match theme.as_str() {
                    "light" => MapTheme::Light,
                    "dark" => MapTheme::Dark,
                    _ => MapTheme::Auto,
                },
                start_view: start_view.map(|v| v.0),
                units,
            },
        })
    }

    pub async fn put_settings(
        &self,
        slug: &str,
        m: MapSettings,
        actor: &str,
    ) -> Result<MapSettings> {
        let project = projects::id_for_slug(&self.db, slug).await?;
        let url = m
            .style_url
            .as_deref()
            .map(str::trim)
            .filter(|u| !u.is_empty());
        let key = m
            .style_key
            .as_deref()
            .map(str::trim)
            .filter(|k| !k.is_empty());
        if m.basemap == Basemap::Style {
            let Some(u) = url else {
                return Err(Error::invalid("give the provider's style URL"));
            };
            if !u.starts_with("https://") || u.len() > 500 {
                return Err(Error::invalid(
                    "the style URL starts with https:// (at most 500 characters)",
                ));
            }
        }
        if key.is_some_and(|k| k.len() > 200) {
            return Err(Error::invalid("the key is at most 200 characters"));
        }
        if let Some(v) = &m.start_view
            && (!valid_point(v.lat, v.lon) || !(0.0..=22.0).contains(&v.zoom))
        {
            return Err(Error::invalid(
                "the start view is a latitude, longitude and zoom 0-22",
            ));
        }
        if m.units != "km" && m.units != "mi" {
            return Err(Error::invalid("distances are in km or mi"));
        }
        let theme = match m.theme {
            MapTheme::Light => "light",
            MapTheme::Dark => "dark",
            MapTheme::Auto => "auto",
        };
        let style = m.basemap == Basemap::Style;
        sqlx::query(
            "INSERT INTO geo.map_settings (project_id, basemap, style_url, style_key, theme,
                                           start_view, units, updated_by)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
             ON CONFLICT (project_id) DO UPDATE SET basemap = excluded.basemap,
                 style_url = excluded.style_url, style_key = excluded.style_key,
                 theme = excluded.theme, start_view = excluded.start_view, units = excluded.units,
                 updated_by = excluded.updated_by, updated_at = now()",
        )
        .bind(project)
        .bind(if style { "style" } else { "openfreemap" })
        .bind(if style { url } else { None })
        .bind(if style { key } else { None })
        .bind(theme)
        .bind(m.start_view.map(Json))
        .bind(&m.units)
        .bind(actor)
        .execute(&self.db)
        .await?;
        self.settings(slug).await
    }
}

/// Drop trail points past each type's keep, and crossings past 90 days.
pub async fn prune(db: &PgPool) -> Result<()> {
    sqlx::query(
        "DELETE FROM geo.trail t USING devices.devices d
         WHERE d.id = t.device_id AND t.ts < now() - make_interval(days => coalesce(
             (SELECT keep_days FROM geo.type_positions tp
              WHERE tp.project_id = d.project_id AND tp.kind = d.kind), 30))",
    )
    .execute(db)
    .await?;
    sqlx::query("DELETE FROM geo.crossings WHERE at < now() - make_interval(days => $1)")
        .bind(CROSSINGS_KEEP_DAYS)
        .execute(db)
        .await?;
    Ok(())
}

struct DeviceRef {
    id: Uuid,
    project_id: Uuid,
    hardware_id: String,
    kind: String,
    labels: serde_json::Map<String, Value>,
}

/// A device of the project, by its id or its hardware id.
async fn device_in(db: &PgPool, slug: &str, device: &str) -> Result<DeviceRef> {
    let id = Uuid::parse_str(device).ok();
    let row: Option<DeviceRow> = sqlx::query_as(
        "SELECT d.id, d.project_id, d.hardware_id, d.kind, d.labels
             FROM devices.devices d JOIN core.projects p ON p.id = d.project_id
             WHERE p.slug = $1 AND (d.id = $2 OR d.hardware_id = $3)",
    )
    .bind(slug)
    .bind(id)
    .bind(device)
    .fetch_optional(db)
    .await?;
    let (id, project_id, hardware_id, kind, labels) =
        row.ok_or_else(|| Error::not_found(format!("device {device}")))?;
    Ok(DeviceRef {
        id,
        project_id,
        hardware_id,
        kind,
        labels: labels.0,
    })
}

fn check_name(n: &str) -> Result<()> {
    let ok = (1..=39).contains(&n.len())
        && n.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && n.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if ok {
        Ok(())
    } else {
        Err(Error::invalid(format!(
            "geofence names are 1-39 of a-z, 0-9 and '-', like north-depot, not {n:?}"
        )))
    }
}

/// `North depot · loading` → `north-depot-loading`.
fn slugify(title: &str) -> String {
    let mut out = String::new();
    for c in title.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out: String = out.trim_end_matches('-').chars().take(39).collect();
    let out = out.trim_end_matches('-').to_owned();
    if out.is_empty() {
        "geofence".to_owned()
    } else {
        out
    }
}

/// Two fields that look like a latitude and a longitude: `lat`/`lon`, `gps_lat`/`gps_lng`…
pub fn suggest(fields: &[&str]) -> Option<(String, String)> {
    let split = |f: &str, ends: &[&str]| {
        ends.iter().find_map(|e| {
            if f == *e {
                Some(String::new())
            } else {
                f.strip_suffix(&format!("_{e}")).map(|p| format!("{p}_"))
            }
        })
    };
    const LAT: &[&str] = &["lat", "latitude"];
    const LON: &[&str] = &["lon", "lng", "long", "longitude"];
    for lat in fields {
        let Some(prefix) = split(lat, LAT) else {
            continue;
        };
        if let Some(lon) = fields
            .iter()
            .find(|f| split(f, LON).as_deref() == Some(prefix.as_str()))
        {
            return Some(((*lat).to_owned(), (*lon).to_owned()));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggests_matching_fields() {
        assert_eq!(
            suggest(&["temp_c", "gps_lat", "gps_lng", "lat"]),
            Some(("gps_lat".into(), "gps_lng".into()))
        );
        assert_eq!(
            suggest(&["latitude", "longitude"]),
            Some(("latitude".into(), "longitude".into()))
        );
        assert_eq!(suggest(&["a_lat", "b_lon"]), None);
        assert_eq!(suggest(&["flat", "temp"]), None);
    }

    #[test]
    fn slugs_titles() {
        assert_eq!(slugify("North depot · loading"), "north-depot-loading");
        assert_eq!(slugify("  ·  "), "geofence");
    }
}
