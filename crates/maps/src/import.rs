//! Moving mapsd's database into Floor (`floord maps-import --from <mapsd database URL>`): its
//! products become owners, its keys keep their hashes (so every product's key keeps working),
//! and its layers, things, the last 30 days of history and the daily usage come over. mapsd's
//! dashboard users, sessions and audit do not: Floor's operators and audit log replace them.
//!
//! Safe to run again, as on the day of the move (once before switching the hostname, once after
//! to catch the last writes): everything is matched on its id, and what changed on Floor since
//! is newer, so it stays.

use serde::Serialize;
use sqlx::PgPool;
use time::{Date, OffsetDateTime};
use uuid::Uuid;

#[derive(Debug, Default, Serialize)]
pub struct Report {
    pub owners: u64,
    pub keys: u64,
    pub layers: u64,
    pub things: u64,
    pub events: u64,
    pub usage: u64,
}

const BATCH: i64 = 5000;

/// A batch of things, a column at a time, for one `unnest` insert.
#[derive(Default)]
struct ThingCols {
    layer: Vec<String>,
    id: Vec<String>,
    geom: Vec<String>,
    name: Vec<String>,
    kind: Vec<String>,
    props: Vec<serde_json::Value>,
    status: Vec<String>,
    detail: Vec<String>,
    status_at: Vec<Option<OffsetDateTime>>,
    live: Vec<Option<serde_json::Value>>,
    live_at: Vec<Option<OffsetDateTime>>,
    created: Vec<OffsetDateTime>,
    updated: Vec<OffsetDateTime>,
    deleted: Vec<Option<OffsetDateTime>>,
}

type KeyRow = (
    Uuid,
    String,
    String,
    String,
    String,
    Vec<u8>,
    Vec<String>,
    bool,
    i32,
    String,
    OffsetDateTime,
    Option<OffsetDateTime>,
    Option<OffsetDateTime>,
);

type LayerRow = (
    String,
    String,
    String,
    String,
    String,
    Vec<String>,
    serde_json::Value,
    OffsetDateTime,
    OffsetDateTime,
    Option<OffsetDateTime>,
);

type ThingRow = (
    String,
    String,
    String,
    String,
    String,
    serde_json::Value,
    String,
    String,
    Option<OffsetDateTime>,
    Option<serde_json::Value>,
    Option<OffsetDateTime>,
    OffsetDateTime,
    OffsetDateTime,
    Option<OffsetDateTime>,
);

pub async fn from_mapsd(floor: &PgPool, mapsd: &PgPool) -> anyhow::Result<Report> {
    let mut r = Report::default();
    let mut tx = floor.begin().await?;

    let products: Vec<(String, String, OffsetDateTime)> =
        sqlx::query_as("SELECT id, name, created_at FROM products")
            .fetch_all(mapsd)
            .await?;
    for (id, name, at) in products {
        r.owners += sqlx::query(
            "INSERT INTO maps.owners (id, name, created_at) VALUES ($1, $2, $3)
             ON CONFLICT (id) DO UPDATE SET name = excluded.name",
        )
        .bind(id)
        .bind(name)
        .bind(at)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    }

    let keys: Vec<KeyRow> = sqlx::query_as(
        "SELECT id, product_id, name, kind, prefix, hash, origins, allow_no_origin, rpm,
                created_by, created_at, stops_at, last_used_at FROM keys",
    )
    .fetch_all(mapsd)
    .await?;
    for k in keys {
        r.keys += sqlx::query(
            "INSERT INTO maps.keys (id, owner, name, kind, prefix, hash, origins, allow_no_origin,
                    rpm, created_by, created_at, stops_at, last_used_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)
             ON CONFLICT (id) DO UPDATE SET owner = excluded.owner, name = excluded.name,
                    kind = excluded.kind, prefix = excluded.prefix, hash = excluded.hash,
                    origins = excluded.origins, allow_no_origin = excluded.allow_no_origin,
                    rpm = excluded.rpm,
                    -- A key revoked on Floor stays revoked: the earlier stop wins.
                    stops_at = CASE
                        WHEN maps.keys.stops_at IS NULL THEN excluded.stops_at
                        WHEN excluded.stops_at IS NULL THEN maps.keys.stops_at
                        ELSE least(maps.keys.stops_at, excluded.stops_at) END,
                    last_used_at = greatest(maps.keys.last_used_at, excluded.last_used_at)",
        )
        .bind(k.0)
        .bind(k.1)
        .bind(k.2)
        .bind(k.3)
        .bind(k.4)
        .bind(k.5)
        .bind(k.6)
        .bind(k.7)
        .bind(k.8)
        .bind(k.9)
        .bind(k.10)
        .bind(k.11)
        .bind(k.12)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    }

    let layers: Vec<LayerRow> = sqlx::query_as(
        "SELECT id, owner_product, name, geometry_type, visibility, public_fields, style,
                created_at, updated_at, last_sync_at FROM layers",
    )
    .fetch_all(mapsd)
    .await?;
    for l in layers {
        r.layers += sqlx::query(
            "INSERT INTO maps.layers (id, owner, name, geometry_type, visibility, public_fields,
                    style, created_at, updated_at, last_sync_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
             ON CONFLICT (id) DO UPDATE SET owner = excluded.owner, name = excluded.name,
                    geometry_type = excluded.geometry_type, visibility = excluded.visibility,
                    public_fields = excluded.public_fields, style = excluded.style,
                    updated_at = excluded.updated_at, last_sync_at = excluded.last_sync_at
              WHERE maps.layers.updated_at <= excluded.updated_at",
        )
        .bind(l.0)
        .bind(l.1)
        .bind(l.2)
        .bind(l.3)
        .bind(l.4)
        .bind(l.5)
        .bind(l.6)
        .bind(l.7)
        .bind(l.8)
        .bind(l.9)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    }

    // Things, a batch at a time, in key order.
    let mut after = (String::new(), String::new());
    loop {
        let rows: Vec<ThingRow> = sqlx::query_as(
            "SELECT layer_id, external_id, ST_AsGeoJSON(geom), name, kind, properties, status,
                    status_detail, status_at, live, live_at, created_at, updated_at, deleted_at
               FROM features WHERE (layer_id, external_id) > ($1, $2)
              ORDER BY layer_id, external_id LIMIT $3",
        )
        .bind(&after.0)
        .bind(&after.1)
        .bind(BATCH)
        .fetch_all(mapsd)
        .await?;
        let Some(last) = rows.last() else { break };
        after = (last.0.clone(), last.1.clone());
        let n = rows.len();
        let mut c = ThingCols::default();
        for t in rows {
            c.layer.push(t.0);
            c.id.push(t.1);
            c.geom.push(t.2);
            c.name.push(t.3);
            c.kind.push(t.4);
            c.props.push(t.5);
            c.status.push(t.6);
            c.detail.push(t.7);
            c.status_at.push(t.8);
            c.live.push(t.9);
            c.live_at.push(t.10);
            c.created.push(t.11);
            c.updated.push(t.12);
            c.deleted.push(t.13);
        }
        sqlx::query(
            "INSERT INTO maps.features (layer_id, external_id, geom, name, kind, properties, status,
                    status_detail, status_at, live, live_at, created_at, updated_at, deleted_at)
             SELECT u.layer_id, u.external_id, ST_SetSRID(ST_GeomFromGeoJSON(u.geom), 4326), u.name,
                    u.kind, u.properties, u.status, u.status_detail, u.status_at, u.live, u.live_at,
                    u.created_at, u.updated_at, u.deleted_at
               FROM unnest($1::text[], $2::text[], $3::text[], $4::text[], $5::text[], $6::jsonb[],
                           $7::text[], $8::text[], $9::timestamptz[], $10::jsonb[], $11::timestamptz[],
                           $12::timestamptz[], $13::timestamptz[], $14::timestamptz[])
                    AS u(layer_id, external_id, geom, name, kind, properties, status, status_detail,
                         status_at, live, live_at, created_at, updated_at, deleted_at)
             ON CONFLICT (layer_id, external_id) DO UPDATE SET geom = excluded.geom,
                    name = excluded.name, kind = excluded.kind, properties = excluded.properties,
                    status = excluded.status, status_detail = excluded.status_detail,
                    status_at = excluded.status_at, live = excluded.live, live_at = excluded.live_at,
                    updated_at = excluded.updated_at, deleted_at = excluded.deleted_at
              WHERE maps.features.updated_at <= excluded.updated_at",
        )
        .bind(&c.layer)
        .bind(&c.id)
        .bind(&c.geom)
        .bind(&c.name)
        .bind(&c.kind)
        .bind(&c.props)
        .bind(&c.status)
        .bind(&c.detail)
        .bind(&c.status_at)
        .bind(&c.live)
        .bind(&c.live_at)
        .bind(&c.created)
        .bind(&c.updated)
        .bind(&c.deleted)
        .execute(&mut *tx)
        .await?;
        r.things += n as u64;
        if (n as i64) < BATCH {
            break;
        }
    }

    // History: the last 30 days, without what an earlier import brought already.
    let events: Vec<(String, String, OffsetDateTime, String)> = sqlx::query_as(
        "SELECT layer_id, external_id, at, text FROM feature_events
          WHERE at > now() - interval '30 days' ORDER BY at, id",
    )
    .fetch_all(mapsd)
    .await?;
    {
        for chunk in events.chunks(BATCH as usize) {
            let (layers, ids, ats, texts): (Vec<_>, Vec<_>, Vec<_>, Vec<_>) =
                chunk.iter().cloned().fold(
                    Default::default(),
                    |mut acc: (Vec<String>, Vec<String>, Vec<OffsetDateTime>, Vec<String>), e| {
                        acc.0.push(e.0);
                        acc.1.push(e.1);
                        acc.2.push(e.2);
                        acc.3.push(e.3);
                        acc
                    },
                );
            r.events += sqlx::query(
                "INSERT INTO maps.feature_events (layer_id, external_id, at, text)
                 SELECT * FROM unnest($1::text[], $2::text[], $3::timestamptz[], $4::text[])
                        AS u(layer_id, external_id, at, text)
                  WHERE NOT EXISTS (SELECT 1 FROM maps.feature_events e
                                     WHERE e.layer_id = u.layer_id AND e.external_id = u.external_id
                                       AND e.at = u.at AND e.text = u.text)",
            )
            .bind(&layers)
            .bind(&ids)
            .bind(&ats)
            .bind(&texts)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        }
    }

    let usage: Vec<(Uuid, Date, String, i64, i64, i64)> =
        sqlx::query_as("SELECT key_id, day, class, count, errors, limited FROM usage_daily")
            .fetch_all(mapsd)
            .await?;
    for u in usage {
        r.usage += sqlx::query(
            "INSERT INTO maps.usage_daily (key_id, day, class, count, errors, limited)
             VALUES ($1, $2, $3, $4, $5, $6)
             ON CONFLICT (key_id, day, class) DO UPDATE SET
                    count = greatest(maps.usage_daily.count, excluded.count),
                    errors = greatest(maps.usage_daily.errors, excluded.errors),
                    limited = greatest(maps.usage_daily.limited, excluded.limited)",
        )
        .bind(u.0)
        .bind(u.1)
        .bind(u.2)
        .bind(u.3)
        .bind(u.4)
        .bind(u.5)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    }

    tx.commit().await?;
    Ok(r)
}
