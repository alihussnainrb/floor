//! The device list for fleets of any size: filters, pages, the counts without the rows, and a
//! device's neighbours in the list.
//!
//! A page continues after its last device's place in the order (keyset paging), so the
//! hundredth page costs what the first does, and a device that joins or leaves meanwhile moves
//! no other. `last_seen_at` changes with every message, so it has no index: one would make each
//! of those writes dearer.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use floor::api::{
    Device, DeviceNeighbor, DeviceNeighbors, DevicePage, DeviceStatus, FleetCount, FleetCounts,
};
use floor_core::{Error, Result};
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Postgres, QueryBuilder};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::registry::{DeviceRow, SELECT};

/// The most devices one page holds, and how many without a `limit`.
const MAX_PAGE: u32 = 500;
const PAGE: u32 = 100;
/// The most devices one request may name.
const MAX_IDS: usize = 100;
/// The most types, firmware versions and organizations counted one by one.
const MAX_GROUPS: usize = 200;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sort {
    /// By hardware id. Nothing a device does moves it, so every page put together is the fleet.
    #[default]
    Id,
    /// What needs someone first: waiting to join, then offline (the longest gone first), then
    /// online and revoked by hardware id.
    Attention,
    /// The last heard from first. One never heard from counts from when it claimed.
    Recent,
}

/// Which devices; everything left out matches any.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct DeviceQuery {
    /// A project's slug. The project's own routes set it.
    pub project: Option<String>,
    pub status: Option<String>,
    /// Approved devices that are connected, or that aren't.
    pub online: Option<bool>,
    /// Part of the hardware id, name, type, firmware version or a label's value.
    pub search: Option<String>,
    /// An Auth organization, by id or slug.
    pub org: Option<String>,
    pub firmware: Option<String>,
    pub kind: Option<String>,
    /// These devices only, by hardware id or Floor id, with commas between them.
    pub ids: Option<String>,
    #[serde(default)]
    pub sort: Sort,
    pub limit: Option<u32>,
    /// `next` of the page before.
    pub cursor: Option<String>,
}

impl DeviceQuery {
    /// Whether the caller reads pages. Those from before pages get the whole list.
    pub fn paged(&self) -> bool {
        self.limit.is_some() || self.cursor.is_some()
    }
}

/// An absent filter and an empty one (`?org=`) are the same.
fn given(v: &Option<String>) -> Option<&str> {
    v.as_deref().map(str::trim).filter(|v| !v.is_empty())
}

/// Where a page ended: the last device's place in each order.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Cursor {
    sort: Sort,
    project: String,
    hardware_id: String,
    id: Uuid,
    rank: i32,
    /// Unix microseconds, as exact as Postgres keeps them.
    at: i64,
}

fn micros(t: OffsetDateTime) -> i64 {
    (t.unix_timestamp_nanos() / 1000) as i64
}

impl Cursor {
    /// `d`'s place, by the same rules as [`RANK`], [`GONE_SINCE`] and [`HEARD`].
    fn after(d: &Device, sort: Sort) -> Self {
        let rank = match d.status {
            DeviceStatus::Pending => 0,
            DeviceStatus::Active if !d.online => 1,
            DeviceStatus::Active => 2,
            DeviceStatus::Revoked => 3,
        };
        let at = match sort {
            Sort::Id => 0,
            Sort::Attention if rank == 1 => d.last_seen_at.map_or(0, micros),
            Sort::Attention => 0,
            Sort::Recent => micros(d.last_seen_at.unwrap_or(d.claimed_at)),
        };
        Self {
            sort,
            project: d.project.clone(),
            hardware_id: d.hardware_id.clone(),
            id: d.id,
            rank,
            at,
        }
    }

    fn encode(&self) -> String {
        URL_SAFE_NO_PAD.encode(serde_json::to_vec(self).unwrap_or_default())
    }

    fn decode(text: &str, sort: Sort) -> Result<Self> {
        let c: Self = URL_SAFE_NO_PAD
            .decode(text)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .ok_or_else(|| {
                Error::invalid("cursor isn't one Floor gave: start from the first page")
            })?;
        if c.sort != sort {
            return Err(Error::invalid(
                "the cursor is from a list in another order: keep `sort` the same from page to page",
            ));
        }
        Ok(c)
    }

    fn at(&self) -> Result<OffsetDateTime> {
        OffsetDateTime::from_unix_timestamp_nanos(i128::from(self.at) * 1000)
            .map_err(|_| Error::invalid("cursor isn't one Floor gave: start from the first page"))
    }
}

const RANK: &str = "(CASE d.status WHEN 'pending' THEN 0 WHEN 'revoked' THEN 3
                          ELSE CASE WHEN d.online THEN 2 ELSE 1 END END)";
/// For an offline device, when it was last heard from; the same for all others.
const GONE_SINCE: &str = "(CASE WHEN d.status = 'active' AND NOT d.online
                                THEN coalesce(d.last_seen_at, to_timestamp(0)) ELSE to_timestamp(0) END)";
const HEARD: &str = "coalesce(d.last_seen_at, d.claimed_at)";

/// The query's `WHERE`, over `devices.devices d`, `core.projects p` and `auth.orgs o`.
async fn push_filters(
    db: &PgPool,
    sql: &mut QueryBuilder<Postgres>,
    q: &DeviceQuery,
) -> Result<()> {
    sql.push("WHERE true");
    let org = given(&q.org);
    if let Some(slug) = given(&q.project) {
        let project = floor_core::projects::id_for_slug(db, slug).await?;
        sql.push(" AND d.project_id = ").push_bind(project);
        if let Some(org) = org {
            // An organization the project doesn't have is a mistake, not an empty list.
            let org = crate::registry::org_id(db, project, org).await?;
            sql.push(" AND d.org_id = ").push_bind(org);
        }
    } else if let Some(org) = org {
        sql.push(" AND (o.slug = ").push_bind(org.to_owned());
        sql.push(" OR o.id::text = ")
            .push_bind(org.to_owned())
            .push(")");
    }
    if let Some(status) = given(&q.status) {
        crate::registry::check_status(status)?;
        sql.push(" AND d.status = ").push_bind(status.to_owned());
    }
    if let Some(online) = q.online {
        sql.push(" AND d.status = 'active' AND d.online = ")
            .push_bind(online);
    }
    if let Some(firmware) = given(&q.firmware) {
        sql.push(" AND d.firmware_version = ")
            .push_bind(firmware.to_owned());
    }
    if let Some(kind) = given(&q.kind) {
        sql.push(" AND d.kind = ").push_bind(kind.to_owned());
    }
    if let Some(ids) = given(&q.ids) {
        let ids: Vec<String> = ids
            .split(',')
            .map(|i| i.trim().to_owned())
            .filter(|i| !i.is_empty())
            .collect();
        if ids.len() > MAX_IDS {
            return Err(Error::invalid(format!(
                "ids takes at most {MAX_IDS} devices at a time"
            )));
        }
        let uuids: Vec<Uuid> = ids.iter().filter_map(|i| i.parse().ok()).collect();
        sql.push(" AND (d.hardware_id = ANY(").push_bind(ids);
        sql.push(") OR d.id = ANY(").push_bind(uuids).push("))");
    }
    if let Some(search) = given(&q.search) {
        // strpos and not LIKE: `_` and `%` are characters like any other here.
        let search = search.to_lowercase();
        sql.push(
            " AND (strpos(lower(concat_ws(E'\\n', d.hardware_id, d.name, d.kind, d.firmware_version)), ",
        )
        .push_bind(search.clone());
        sql.push(
            ") > 0 OR EXISTS (SELECT 1 FROM jsonb_each_text(d.labels) l WHERE strpos(lower(l.value), ",
        )
        .push_bind(search);
        sql.push(") > 0))");
    }
    Ok(())
}

/// Every matching device, for callers that don't read pages.
pub async fn all(db: &PgPool, q: &DeviceQuery) -> Result<Vec<Device>> {
    let mut sql = QueryBuilder::new(SELECT);
    push_filters(db, &mut sql, q).await?;
    push_order(&mut sql, q);
    let rows: Vec<DeviceRow> = sql.build_query_as().fetch_all(db).await?;
    Ok(rows.into_iter().map(Into::into).collect())
}

fn push_order(sql: &mut QueryBuilder<Postgres>, q: &DeviceQuery) {
    match q.sort {
        // In one project the slug is the same for all, and the index on the hardware id serves.
        Sort::Id if given(&q.project).is_some() => sql.push(" ORDER BY d.hardware_id"),
        Sort::Id => sql.push(" ORDER BY p.slug, d.hardware_id"),
        Sort::Attention => sql.push(format!(
            " ORDER BY {RANK}, {GONE_SINCE}, d.hardware_id, d.id"
        )),
        Sort::Recent => sql.push(format!(" ORDER BY {HEARD} DESC, d.id DESC")),
    };
}

/// One page of the matching devices.
pub async fn page(db: &PgPool, q: &DeviceQuery) -> Result<DevicePage> {
    let limit = q.limit.unwrap_or(PAGE);
    if !(1..=MAX_PAGE).contains(&limit) {
        return Err(Error::invalid(format!("limit must be 1-{MAX_PAGE}")));
    }
    let mut sql = QueryBuilder::new(SELECT);
    push_filters(db, &mut sql, q).await?;
    if let Some(cursor) = given(&q.cursor) {
        let c = Cursor::decode(cursor, q.sort)?;
        let at = c.at()?;
        match q.sort {
            Sort::Id if given(&q.project).is_some() => {
                sql.push(" AND d.hardware_id > ").push_bind(c.hardware_id);
            }
            Sort::Id => {
                sql.push(" AND (p.slug, d.hardware_id) > (")
                    .push_bind(c.project);
                sql.push(", ").push_bind(c.hardware_id).push(")");
            }
            Sort::Attention => {
                sql.push(format!(
                    " AND ({RANK}, {GONE_SINCE}, d.hardware_id, d.id) > ("
                ))
                .push_bind(c.rank);
                sql.push(", ").push_bind(at);
                sql.push(", ").push_bind(c.hardware_id);
                sql.push(", ").push_bind(c.id).push(")");
            }
            Sort::Recent => {
                sql.push(format!(" AND ({HEARD}, d.id) < (")).push_bind(at);
                sql.push(", ").push_bind(c.id).push(")");
            }
        }
    }
    push_order(&mut sql, q);
    // One more than asked for says whether another page follows.
    sql.push(" LIMIT ").push_bind(i64::from(limit) + 1);
    let rows: Vec<DeviceRow> = sql.build_query_as().fetch_all(db).await?;
    let more = rows.len() > limit as usize;
    let devices: Vec<Device> = rows
        .into_iter()
        .take(limit as usize)
        .map(Into::into)
        .collect();
    let next = devices
        .last()
        .filter(|_| more)
        .map(|d| Cursor::after(d, q.sort).encode());
    Ok(DevicePage { devices, next })
}

#[derive(sqlx::FromRow)]
struct CountRow {
    /// Which of the groupings the row is of: `state`, `kind`, `firmware` or `org`.
    of: String,
    status: Option<String>,
    online: Option<bool>,
    name: Option<String>,
    n: i64,
}

/// How many devices match, by state, type, firmware version and organization.
pub async fn counts(db: &PgPool, q: &DeviceQuery) -> Result<FleetCounts> {
    let mut sql = QueryBuilder::new(
        "SELECT CASE WHEN GROUPING(d.status) = 0 THEN 'state' WHEN GROUPING(d.kind) = 0 THEN 'kind'
                     WHEN GROUPING(d.firmware_version) = 0 THEN 'firmware' ELSE 'org' END AS of,
                d.status, d.online,
                CASE WHEN GROUPING(d.kind) = 0 THEN d.kind
                     WHEN GROUPING(d.firmware_version) = 0 THEN d.firmware_version
                     WHEN GROUPING(o.slug) = 0 THEN o.slug END AS name,
                count(*) AS n
         FROM devices.devices d JOIN core.projects p ON p.id = d.project_id
         LEFT JOIN auth.orgs o ON o.id = d.org_id ",
    );
    push_filters(db, &mut sql, q).await?;
    sql.push(
        " GROUP BY GROUPING SETS ((d.status, d.online), (d.kind), (d.firmware_version), (o.slug))
          ORDER BY n DESC, name",
    );
    let rows: Vec<CountRow> = sql.build_query_as().fetch_all(db).await?;
    let mut c = FleetCounts::default();
    for r in rows {
        if r.of == "state" {
            c.total += r.n;
            match (r.status.as_deref(), r.online) {
                (Some("pending"), _) => c.pending += r.n,
                (Some("revoked"), _) => c.revoked += r.n,
                (_, Some(true)) => c.online += r.n,
                _ => c.offline += r.n,
            }
            continue;
        }
        let list = match r.of.as_str() {
            "kind" => &mut c.kinds,
            "firmware" => &mut c.firmware,
            _ => &mut c.orgs,
        };
        // Devices without one are the rest of the total.
        if let Some(name) = r.name.filter(|n| !n.is_empty())
            && list.len() < MAX_GROUPS
        {
            list.push(FleetCount { name, devices: r.n });
        }
    }
    Ok(c)
}

/// Where a device is in its project's list ([`Sort::Attention`], without those waiting to join),
/// and the ones before and after it. None for a device that isn't in it.
pub async fn neighbors(db: &PgPool, project: Uuid, id: Uuid) -> Result<Option<DeviceNeighbors>> {
    #[derive(sqlx::FromRow)]
    struct Row {
        at: i64,
        total: i64,
        prev: Option<Uuid>,
        prev_hw: Option<String>,
        next: Option<Uuid>,
        next_hw: Option<String>,
    }
    let row: Option<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT at, total, prev, prev_hw, next, next_hw FROM (
             SELECT d.id, row_number() OVER w AS at, count(*) OVER () AS total,
                    lag(d.id) OVER w AS prev, lag(d.hardware_id) OVER w AS prev_hw,
                    lead(d.id) OVER w AS next, lead(d.hardware_id) OVER w AS next_hw
             FROM devices.devices d WHERE d.project_id = $1 AND d.status <> 'pending'
             WINDOW w AS (ORDER BY {RANK}, {GONE_SINCE}, d.hardware_id, d.id)
         ) l WHERE id = $2"
    )))
    .bind(project)
    .bind(id)
    .fetch_optional(db)
    .await?;
    let one = |id: Option<Uuid>, hardware_id: Option<String>| {
        id.zip(hardware_id)
            .map(|(id, hardware_id)| DeviceNeighbor { id, hardware_id })
    };
    Ok(row.map(|r| DeviceNeighbors {
        at: r.at,
        total: r.total,
        prev: one(r.prev, r.prev_hw),
        next: one(r.next, r.next_hw),
    }))
}
