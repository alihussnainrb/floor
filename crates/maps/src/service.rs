//! Writing and reading things. Every write to a layer takes that layer's row lock, so two syncs
//! of one layer never interleave, and every change it made goes out live once it is committed.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgConnection;
use time::OffsetDateTime;

use crate::MapsState;
use crate::access::{Caller, Visibility};
use crate::error::MapsError;
use crate::layers::{
    DRAW_HEAD, DRAW_ICON, DRAW_PIE, ICONS, Layer, PLATFORM, SIGNALS_LAYER, Style, valid_colour,
    valid_external_id, valid_layer_id, valid_status,
};
use crate::live::Change as LiveChange;
use crate::things::{
    Feature, In, Item, Row, State, canonical_geometry, canonical_properties, diff, feature, micros,
    normalise, status_text,
};

pub const MAX_SYNC: usize = 50_000;
pub const MAX_LIVE: usize = 5_000;

const ROW_COLUMNS: &str = "external_id, ST_AsGeoJSON(geom, 7), name, kind, properties::text, \
    status, status_detail, status_at, updated_at, deleted_at IS NOT NULL, coalesce(live::text, '')";

type RowTuple = (
    String,
    String,
    String,
    String,
    String,
    String,
    String,
    Option<OffsetDateTime>,
    OffsetDateTime,
    bool,
    String,
);

fn scan(l: &Layer, r: RowTuple) -> (String, Row) {
    let geom = serde_json::from_str::<Value>(&r.1)
        .ok()
        .and_then(|g| canonical_geometry(Some(&g), &l.geometry_type).ok())
        .unwrap_or(r.1);
    let props = serde_json::from_str::<Value>(&r.4)
        .ok()
        .and_then(|p| canonical_properties(Some(&p)).ok())
        .unwrap_or(r.4);
    (
        r.0,
        Row {
            geom,
            name: r.2,
            kind: r.3,
            props,
            status: r.5,
            detail: r.6,
            status_at: r.7,
            updated_at: Some(r.8),
            deleted: r.9,
            live: r.10,
        },
    )
}

fn refused(msg: impl Into<String>) -> MapsError {
    MapsError::new(422, "refused", msg)
}

fn not_found(what: &str) -> MapsError {
    MapsError::new(404, "not_found", format!("There is no {what}."))
}

async fn lock_layer(tx: &mut PgConnection, id: &str) -> sqlx::Result<()> {
    sqlx::query("SELECT 1 FROM maps.layers WHERE id = $1 FOR UPDATE")
        .bind(id)
        .execute(tx)
        .await
        .map(|_| ())
}

async fn one_row(
    tx: &mut PgConnection,
    l: &Layer,
    id: &str,
    live_only: bool,
) -> sqlx::Result<Option<Row>> {
    let row: Option<RowTuple> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {ROW_COLUMNS} FROM maps.features WHERE layer_id = $1 AND external_id = $2{}",
        if live_only {
            " AND deleted_at IS NULL"
        } else {
            ""
        }
    )))
    .bind(&l.id)
    .bind(id)
    .fetch_optional(tx)
    .await?;
    Ok(row.map(|r| scan(l, r).1))
}

struct Pending {
    id: String,
    change: crate::things::Change,
}

#[derive(Debug, Default, Serialize)]
pub struct SyncResult {
    pub added: usize,
    pub changed: usize,
    pub removed: usize,
    pub unchanged: usize,
}

#[derive(Debug, Default, Serialize)]
pub struct LiveResult {
    pub applied: i64,
    /// Older than the value already kept.
    pub stale: i64,
    /// No such thing in the layer.
    pub unknown: i64,
}

#[derive(Debug, Default)]
pub struct Query {
    pub layers: Vec<String>,
    pub bbox: Option<[f64; 4]>,
    pub q: String,
    pub limit: i64,
}

#[derive(Debug, Default, Deserialize)]
pub struct Patch {
    pub name: Option<String>,
    pub visibility: Option<Visibility>,
    pub public_fields: Option<Vec<String>>,
    pub style: Option<Style>,
}

impl MapsState {
    fn now(&self) -> OffsetDateTime {
        micros(OffsetDateTime::now_utc())
    }

    /// The layer, if `c` may change it: its owner's server key, or an operator for the
    /// platform's own layers.
    fn writable(&self, c: &Caller, layer: &str) -> Result<std::sync::Arc<Layer>, MapsError> {
        let l = self
            .registry
            .get(layer)
            .ok_or_else(|| not_found(&format!("layer {layer}")))?;
        if (c.is_operator() && l.owner == PLATFORM) || c.owns(&l.owner) {
            return Ok(l);
        }
        Err(MapsError::new(
            403,
            "not_owner",
            format!("Only {}'s server key can change this layer.", l.owner_name),
        ))
    }

    /// Sends committed changes to SSE listeners and to the owner's project on the hub.
    pub(crate) fn announce(&self, changes: Vec<LiveChange>) {
        if changes.is_empty() {
            return;
        }
        if let Some(hub) = &self.hub {
            for c in &changes {
                let project = self
                    .registry
                    .get(&c.layer)
                    .and_then(|l| self.owners.project_of(&l.owner));
                if let Some(slug) = project
                    && hub.listening(&slug)
                {
                    hub.publish(
                        &slug,
                        format!("app:maps.{}", c.layer),
                        serde_json::to_value(c).unwrap_or_default(),
                    );
                }
            }
        }
        self.broker.publish(changes);
    }

    async fn apply(
        &self,
        tx: &mut PgConnection,
        l: &Layer,
        changes: Vec<Pending>,
        removed: Vec<String>,
    ) -> sqlx::Result<Vec<LiveChange>> {
        let now = self.now();
        let mut out = Vec::new();
        let (mut ids, mut geoms, mut names, mut kinds, mut props) =
            (vec![], vec![], vec![], vec![], vec![]);
        let (mut statuses, mut details, mut status_ats) = (vec![], vec![], vec![]);
        let (mut ev_ids, mut ev_texts) = (vec![], vec![]);
        for p in changes {
            if p.change.state == State::Unchanged {
                continue;
            }
            let mut w = p.change.write;
            w.updated_at = Some(now);
            for e in p.change.events {
                ev_ids.push(p.id.clone());
                ev_texts.push(e);
            }
            let mut c = LiveChange::new(
                if p.change.status_only {
                    "status"
                } else {
                    "upsert"
                },
                &l.id,
                &p.id,
                now,
            );
            c.status = w.status.clone();
            if !p.change.status_only {
                c.feature = serde_json::to_value(feature(l, &p.id, &w, false)).ok();
            }
            out.push(c);
            ids.push(p.id);
            geoms.push(w.geom);
            names.push(w.name);
            kinds.push(w.kind);
            props.push(w.props);
            statuses.push(w.status);
            details.push(w.detail);
            status_ats.push(w.status_at);
        }
        if !ids.is_empty() {
            sqlx::query(
                "INSERT INTO maps.features (layer_id, external_id, geom, name, kind, properties,
                        status, status_detail, status_at, updated_at, deleted_at)
                 SELECT $1, u.id, ST_SetSRID(ST_GeomFromGeoJSON(u.geom), 4326), u.name, u.kind,
                        u.props::jsonb, u.status, u.detail, u.status_at, $10, NULL
                   FROM unnest($2::text[], $3::text[], $4::text[], $5::text[], $6::text[],
                               $7::text[], $8::text[], $9::timestamptz[])
                        AS u(id, geom, name, kind, props, status, detail, status_at)
                 ON CONFLICT (layer_id, external_id) DO UPDATE SET geom = excluded.geom,
                        name = excluded.name, kind = excluded.kind, properties = excluded.properties,
                        status = excluded.status, status_detail = excluded.status_detail,
                        status_at = excluded.status_at, updated_at = excluded.updated_at,
                        deleted_at = NULL",
            )
            .bind(&l.id)
            .bind(&ids)
            .bind(&geoms)
            .bind(&names)
            .bind(&kinds)
            .bind(&props)
            .bind(&statuses)
            .bind(&details)
            .bind(&status_ats)
            .bind(now)
            .execute(&mut *tx)
            .await?;
        }
        if !removed.is_empty() {
            sqlx::query(
                "UPDATE maps.features SET deleted_at = $3, updated_at = $3, live = NULL, live_at = NULL
                  WHERE layer_id = $1 AND external_id = ANY ($2) AND deleted_at IS NULL",
            )
            .bind(&l.id)
            .bind(&removed)
            .bind(now)
            .execute(&mut *tx)
            .await?;
            for id in removed {
                ev_ids.push(id.clone());
                ev_texts.push("Removed".into());
                out.push(LiveChange::new("delete", &l.id, &id, now));
            }
        }
        if !ev_ids.is_empty() {
            sqlx::query(
                "INSERT INTO maps.feature_events (layer_id, external_id, at, text)
                 SELECT $1, e.id, $4, e.text FROM unnest($2::text[], $3::text[]) AS e(id, text)",
            )
            .bind(&l.id)
            .bind(&ev_ids)
            .bind(&ev_texts)
            .bind(now)
            .execute(&mut *tx)
            .await?;
        }
        Ok(out)
    }

    /// `PUT /v1/layers/{layer}`: makes the layer, or renames it. Only the owner's server key.
    pub async fn ensure_layer(
        &self,
        c: &Caller,
        id: &str,
        name: &str,
        geometry_type: &str,
    ) -> Result<(std::sync::Arc<Layer>, bool), MapsError> {
        if !valid_layer_id(id) {
            return Err(refused(
                "A layer id is <product>.<name> in lower case, such as traffic.junctions.",
            ));
        }
        let owner = id.split_once('.').map(|(o, _)| o).unwrap_or_default();
        if !c.owns(owner) {
            return Err(MapsError::new(
                403,
                "not_owner",
                format!(
                    "A layer named {owner}.* belongs to that product, and only its server key can make it."
                ),
            ));
        }
        if !crate::things::valid_geometry_type(geometry_type) {
            return Err(refused("geometry_type is point, line or polygon."));
        }
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 80 {
            return Err(refused("A layer needs a name of up to 80 characters."));
        }
        if let Some(l) = self.registry.get(id) {
            if l.geometry_type != geometry_type {
                return Err(refused(format!(
                    "This layer holds {} things; its geometry cannot change.",
                    l.geometry_type
                )));
            }
            if l.name != name {
                sqlx::query("UPDATE maps.layers SET name = $2, updated_at = now() WHERE id = $1")
                    .bind(id)
                    .bind(name)
                    .execute(&self.db)
                    .await?;
                self.registry.load(&self.db).await?;
            }
            return Ok((self.registry.get(id).unwrap_or(l), false));
        }
        let style = serde_json::to_value(Style::first(id, geometry_type)).unwrap_or_default();
        sqlx::query(
            "INSERT INTO maps.layers (id, owner, name, geometry_type, style)
             VALUES ($1, $2, $3, $4, $5) ON CONFLICT (id) DO NOTHING",
        )
        .bind(id)
        .bind(owner)
        .bind(name)
        .bind(geometry_type)
        .bind(&style)
        .execute(&self.db)
        .await?;
        self.registry.load(&self.db).await?;
        floor_ops::audit::system(
            &self.db,
            &c.actor(),
            "maps.layers.create",
            id,
            self.owners.project_of(owner).as_deref(),
        )
        .await;
        let l = self
            .registry
            .get(id)
            .ok_or_else(|| not_found(&format!("layer {id}")))?;
        Ok((l, true))
    }

    /// `PUT …/features/{id}`: one thing, added or changed.
    pub async fn put(
        &self,
        c: &Caller,
        layer: &str,
        id: &str,
        input: &In,
    ) -> Result<State, MapsError> {
        let l = self.writable(c, layer)?;
        let it = normalise(&l, id, input, self.now()).map_err(refused)?;
        let mut tx = self.db.begin().await?;
        lock_layer(&mut tx, &l.id).await?;
        let old = one_row(&mut tx, &l, id, false).await?;
        let change = diff(&l, old.as_ref(), &it);
        let state = change.state;
        let out = self
            .apply(
                &mut tx,
                &l,
                vec![Pending {
                    id: id.to_owned(),
                    change,
                }],
                vec![],
            )
            .await?;
        tx.commit().await?;
        self.announce(out);
        if state != State::Unchanged {
            self.after_write().await;
        }
        Ok(state)
    }

    /// `PATCH …/features/{id}/status`: whether the status was taken (an older one is not).
    pub async fn set_status(
        &self,
        c: &Caller,
        layer: &str,
        id: &str,
        status: &str,
        detail: &str,
        at: Option<OffsetDateTime>,
    ) -> Result<bool, MapsError> {
        let l = self.writable(c, layer)?;
        let mut tx = self.db.begin().await?;
        lock_layer(&mut tx, &l.id).await?;
        let old = one_row(&mut tx, &l, id, true)
            .await?
            .ok_or_else(|| not_found(&format!("thing {id} in {}", l.id)))?;
        let input = In {
            geometry: serde_json::from_str(&old.geom).ok(),
            name: old.name.clone(),
            kind: old.kind.clone(),
            properties: serde_json::from_str(&old.props).ok(),
            status: status.to_owned(),
            status_detail: detail.to_owned(),
            status_at: at,
            ..In::default()
        };
        let it = normalise(&l, id, &input, self.now()).map_err(refused)?;
        let change = diff(&l, Some(&old), &it);
        let applied = change.write.status_at == it.row.status_at;
        let out = self
            .apply(
                &mut tx,
                &l,
                vec![Pending {
                    id: id.to_owned(),
                    change,
                }],
                vec![],
            )
            .await?;
        tx.commit().await?;
        self.announce(out);
        Ok(applied)
    }

    pub async fn delete(&self, c: &Caller, layer: &str, id: &str) -> Result<bool, MapsError> {
        let l = self.writable(c, layer)?;
        let mut tx = self.db.begin().await?;
        lock_layer(&mut tx, &l.id).await?;
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM maps.features
                             WHERE layer_id = $1 AND external_id = $2 AND deleted_at IS NULL)",
        )
        .bind(&l.id)
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        if !exists {
            return Ok(false);
        }
        let out = self.apply(&mut tx, &l, vec![], vec![id.to_owned()]).await?;
        tx.commit().await?;
        self.announce(out);
        self.after_write().await;
        Ok(true)
    }

    /// `POST …/sync`: the layer becomes exactly this list.
    pub async fn sync(
        &self,
        c: &Caller,
        layer: &str,
        list: &[In],
    ) -> Result<SyncResult, MapsError> {
        let mut res = SyncResult::default();
        let l = self.writable(c, layer)?;
        if list.len() > MAX_SYNC {
            return Err(refused(format!(
                "A sync may carry at most {MAX_SYNC} things; this one has {}.",
                list.len()
            )));
        }
        let now = self.now();
        let mut seen = HashSet::new();
        let mut items: Vec<Item> = Vec::with_capacity(list.len());
        for (i, input) in list.iter().enumerate() {
            if !seen.insert(input.id.clone()) {
                return Err(refused(format!("{:?} is listed twice.", input.id)));
            }
            items.push(
                normalise(&l, &input.id, input, now)
                    .map_err(|e| refused(format!("Thing {} ({:?}): {e}", i + 1, input.id)))?,
            );
        }
        let mut tx = self.db.begin().await?;
        lock_layer(&mut tx, &l.id).await?;
        let rows: Vec<RowTuple> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {ROW_COLUMNS} FROM maps.features WHERE layer_id = $1"
        )))
        .bind(&l.id)
        .fetch_all(&mut *tx)
        .await?;
        let existing: HashMap<String, Row> = rows.into_iter().map(|r| scan(&l, r)).collect();
        let mut pending = Vec::with_capacity(items.len());
        for it in &items {
            let change = diff(&l, existing.get(&it.id), it);
            match change.state {
                State::Added => res.added += 1,
                State::Changed => res.changed += 1,
                State::Unchanged => res.unchanged += 1,
            }
            pending.push(Pending {
                id: it.id.clone(),
                change,
            });
        }
        let mut removed: Vec<String> = existing
            .iter()
            .filter(|(id, r)| !r.deleted && !seen.contains(*id))
            .map(|(id, _)| id.clone())
            .collect();
        removed.sort();
        res.removed = removed.len();
        let out = self.apply(&mut tx, &l, pending, removed).await?;
        sqlx::query("UPDATE maps.layers SET last_sync_at = $2 WHERE id = $1")
            .bind(&l.id)
            .bind(now)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        // last_sync_at, for the console.
        let _ = self.registry.load(&self.db).await;
        let wrote = !out.is_empty();
        self.announce(out);
        if wrote {
            self.after_write().await;
        }
        Ok(res)
    }

    /// `GET /v1/features`: the things `c` can see, as GeoJSON features.
    pub async fn features(&self, c: &Caller, q: Query) -> Result<Vec<Feature>, MapsError> {
        let visible: HashMap<String, std::sync::Arc<Layer>> = self
            .registry
            .visible(c)
            .into_iter()
            .map(|l| (l.id.clone(), l))
            .collect();
        let ids: Vec<String> = if q.layers.is_empty() {
            visible.keys().cloned().collect()
        } else {
            for id in &q.layers {
                if !visible.contains_key(id) {
                    return Err(MapsError::new(
                        403,
                        "not_visible",
                        format!("There is no layer {id} this key can see."),
                    ));
                }
            }
            q.layers.clone()
        };
        let limit = match q.limit {
            n if n <= 0 => 2000,
            n => n.min(10_000),
        };
        let b = q.bbox.map(|b| b.map(Some)).unwrap_or([None; 4]);
        let like = match q.q.trim() {
            "" => String::new(),
            t => format!(
                "%{}%",
                t.replace('\\', "\\\\")
                    .replace('%', "\\%")
                    .replace('_', "\\_")
            ),
        };
        let rows: Vec<(String, RowTuple)> =
            sqlx::query_as::<_, FeatureTuple>(sqlx::AssertSqlSafe(format!(
                "SELECT layer_id, {ROW_COLUMNS} FROM maps.features
              WHERE deleted_at IS NULL AND layer_id = ANY ($1)
                AND ($2::float8 IS NULL OR geom && ST_MakeEnvelope($2, $3, $4, $5, 4326))
                AND ($6 = '' OR name ILIKE $6 OR external_id ILIKE $6)
              ORDER BY layer_id, external_id LIMIT $7"
            )))
            .bind(&ids)
            .bind(b[0])
            .bind(b[1])
            .bind(b[2])
            .bind(b[3])
            .bind(&like)
            .bind(limit)
            .fetch_all(&self.db)
            .await?
            .into_iter()
            .map(split_feature)
            .collect();
        let public = c.public_only();
        Ok(rows
            .into_iter()
            .filter_map(|(layer, r)| {
                let l = visible.get(&layer)?;
                let (id, row) = scan(l, r);
                Some(feature(l, &id, &row, public))
            })
            .collect())
    }

    /// One thing with its last 20 events, for the console.
    pub async fn one(&self, layer: &str, id: &str) -> Result<(Feature, Vec<Value>), MapsError> {
        let l = self
            .registry
            .get(layer)
            .ok_or_else(|| not_found(&format!("layer {layer}")))?;
        let mut conn = self.db.acquire().await?;
        let row = one_row(&mut conn, &l, id, true)
            .await?
            .ok_or_else(|| not_found(&format!("thing {id} in {layer}")))?;
        let history: Vec<(OffsetDateTime, String)> = sqlx::query_as(
            "SELECT at, text FROM maps.feature_events WHERE layer_id = $1 AND external_id = $2
              ORDER BY at DESC, id DESC LIMIT 20",
        )
        .bind(layer)
        .bind(id)
        .fetch_all(&mut *conn)
        .await?;
        let history = history
            .into_iter()
            .map(|(at, text)| {
                json!({"at": at.format(&time::format_description::well_known::Rfc3339).unwrap_or_default(), "text": text})
            })
            .collect();
        Ok((feature(&l, id, &row, false), history))
    }

    /// Things per layer and status.
    pub async fn counts(&self) -> sqlx::Result<BTreeMap<String, BTreeMap<String, i64>>> {
        let rows: Vec<(String, String, i64)> = sqlx::query_as(
            "SELECT layer_id, status, count(*) FROM maps.features WHERE deleted_at IS NULL GROUP BY 1, 2",
        )
        .fetch_all(&self.db)
        .await?;
        let mut out: BTreeMap<String, BTreeMap<String, i64>> = BTreeMap::new();
        for (layer, status, n) in rows {
            *out.entry(layer).or_default().entry(status).or_default() += n;
        }
        Ok(out)
    }

    /// An operator changes a layer's name, visibility, public fields or style.
    pub async fn update_layer(
        &self,
        id: &str,
        p: Patch,
    ) -> Result<std::sync::Arc<Layer>, MapsError> {
        let l = self
            .registry
            .get(id)
            .ok_or_else(|| not_found(&format!("layer {id}")))?;
        let mut l = (*l).clone();
        if let Some(n) = p.name {
            let n = n.trim();
            if n.is_empty() || n.chars().count() > 80 {
                return Err(refused("A layer needs a name of up to 80 characters."));
            }
            l.name = n.to_owned();
        }
        if let Some(v) = p.visibility {
            l.visibility = v;
        }
        if let Some(fs) = p.public_fields {
            l.public_fields = fs
                .into_iter()
                .map(|f| f.trim().to_owned())
                .filter(|f| !f.is_empty() && f.len() <= 64)
                .collect();
        }
        if let Some(st) = p.style {
            if !ICONS.contains(&st.icon.as_str()) {
                return Err(refused(
                    "The icon is one of signal, junction, lamp, gateway, parking or dot.",
                ));
            }
            if !(0.0..=22.0).contains(&st.minzoom) {
                return Err(refused("The minimum zoom is between 0 and 22."));
            }
            if st
                .colors
                .iter()
                .any(|(s, c)| !valid_status(s) || !valid_colour(c))
            {
                return Err(refused(
                    "Each colour is a status word and a #RRGGBB colour.",
                ));
            }
            if st.rotate.as_deref().is_some_and(|r| r != "heading") {
                return Err(refused(
                    "A layer turns with its things' heading, or not at all.",
                ));
            }
            if ![DRAW_ICON, DRAW_PIE, DRAW_HEAD].contains(&st.draw.as_str()) {
                return Err(refused(
                    "A layer is drawn as its icon, as a junction's pie, or as a signal head.",
                ));
            }
            if st.draw != DRAW_ICON && l.geometry_type != "point" {
                return Err(refused(
                    "Only a layer of points can be drawn as a pie or a signal head.",
                ));
            }
            l.style = st;
        }
        sqlx::query(
            "UPDATE maps.layers SET name = $2, visibility = $3, public_fields = $4, style = $5,
                    updated_at = now() WHERE id = $1",
        )
        .bind(id)
        .bind(&l.name)
        .bind(l.visibility.as_str())
        .bind(&l.public_fields)
        .bind(serde_json::to_value(&l.style).unwrap_or_default())
        .execute(&self.db)
        .await?;
        self.registry.load(&self.db).await?;
        self.registry
            .get(id)
            .ok_or_else(|| not_found(&format!("layer {id}")))
    }

    pub async fn prune_history(&self) -> sqlx::Result<()> {
        sqlx::query("DELETE FROM maps.feature_events WHERE at < now() - interval '30 days'")
            .execute(&self.db)
            .await
            .map(|_| ())
    }

    /// `PATCH /v1/layers/{layer}/live`: what each thing shows now. A value older than the one
    /// kept is stale and left; only values that differ go out live.
    pub async fn set_live(
        &self,
        c: &Caller,
        layer: &str,
        at: Option<OffsetDateTime>,
        values: &serde_json::Map<String, Value>,
    ) -> Result<LiveResult, MapsError> {
        let l = self.writable(c, layer)?;
        if values.len() > MAX_LIVE {
            return Err(refused(format!(
                "A live call may carry at most {MAX_LIVE} things; this one has {}.",
                values.len()
            )));
        }
        let when = micros(
            at.map(|t| t.to_offset(time::UtcOffset::UTC))
                .unwrap_or_else(OffsetDateTime::now_utc),
        );
        let mut input = serde_json::Map::new();
        let mut ids: Vec<&String> = values.keys().collect();
        ids.sort();
        for id in &ids {
            if !valid_external_id(id) {
                return Err(refused(format!(
                    "{id:?} is not a usable id: letters, digits and . _ : - only, up to 128."
                )));
            }
            let v = normalise_live(&values[*id]).map_err(|e| refused(format!("{id}: {e}.")))?;
            input.insert((*id).clone(), v);
        }
        if input.is_empty() {
            return Ok(LiveResult::default());
        }
        let (known, applied, changed): (i64, i64, Value) = sqlx::query_as(
            "WITH input AS (SELECT key AS id, value AS live FROM jsonb_each($2::jsonb)),
             old AS (
                 SELECT f.external_id, f.live FROM maps.features f JOIN input i ON i.id = f.external_id
                  WHERE f.layer_id = $1 AND f.deleted_at IS NULL
             ),
             upd AS (
                 UPDATE maps.features f SET live = i.live, live_at = $3 FROM input i
                  WHERE f.layer_id = $1 AND f.external_id = i.id AND f.deleted_at IS NULL
                    AND (f.live_at IS NULL OR f.live_at <= $3)
                 RETURNING f.external_id, f.live
             )
             SELECT (SELECT count(*) FROM old), (SELECT count(*) FROM upd),
                    coalesce((SELECT jsonb_object_agg(u.external_id, u.live) FROM upd u
                                JOIN old o USING (external_id) WHERE o.live IS DISTINCT FROM u.live),
                             '{}'::jsonb)",
        )
        .bind(&l.id)
        .bind(Value::Object(input.clone()))
        .bind(when)
        .fetch_one(&self.db)
        .await?;
        let res = LiveResult {
            applied,
            stale: known - applied,
            unknown: input.len() as i64 - known,
        };
        if let Value::Object(news) = changed {
            let out: Vec<LiveChange> = ids
                .iter()
                .filter_map(|id| {
                    let v = news.get(*id)?;
                    let mut c = LiveChange::new("live", &l.id, id, when);
                    c.live = Some(v.clone());
                    Some(c)
                })
                .collect();
            self.announce(out);
        }
        Ok(res)
    }

    /// Each signalised junction is `linked` while some product's thing names it as its
    /// `signal_id`, and `unmanaged` otherwise.
    async fn relink(&self) -> Result<(), MapsError> {
        let Some(l) = self.registry.get(SIGNALS_LAYER) else {
            return Ok(());
        };
        let now = self.now();
        let mut tx = self.db.begin().await?;
        lock_layer(&mut tx, &l.id).await?;
        let flips: Vec<(String, String, String)> = sqlx::query_as(
            "WITH links AS (
                 SELECT DISTINCT ON (f.properties->>'signal_id') f.properties->>'signal_id' AS sid,
                        coalesce(nullif(f.name, ''), f.layer_id || '/' || f.external_id) AS by
                   FROM maps.features f
                  WHERE f.deleted_at IS NULL AND f.properties ? 'signal_id' AND f.layer_id NOT LIKE 'maps.%'
                  ORDER BY f.properties->>'signal_id', f.layer_id, f.external_id
             ),
             want AS (
                 SELECT s.external_id,
                        CASE WHEN k.sid IS NULL THEN 'unmanaged' ELSE 'linked' END AS status,
                        coalesce(k.by, '') AS detail
                   FROM maps.features s LEFT JOIN links k ON k.sid = s.external_id
                  WHERE s.layer_id = $1 AND s.deleted_at IS NULL
             )
             UPDATE maps.features s SET status = w.status, status_detail = w.detail, status_at = $2, updated_at = $2
               FROM want w
              WHERE s.layer_id = $1 AND s.external_id = w.external_id AND s.deleted_at IS NULL
                AND (s.status <> w.status OR s.status_detail <> w.detail)
             RETURNING s.external_id, s.status, s.status_detail",
        )
        .bind(&l.id)
        .bind(now)
        .fetch_all(&mut *tx)
        .await?;
        if flips.is_empty() {
            return Ok(());
        }
        let ids: Vec<&String> = flips.iter().map(|f| &f.0).collect();
        let texts: Vec<String> = flips
            .iter()
            .map(|(_, s, d)| status_text(&l, s, d))
            .collect();
        sqlx::query(
            "INSERT INTO maps.feature_events (layer_id, external_id, at, text)
             SELECT $1, e.id, $4, e.text FROM unnest($2::text[], $3::text[]) AS e(id, text)",
        )
        .bind(&l.id)
        .bind(&ids)
        .bind(&texts)
        .bind(now)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        self.announce(
            flips
                .into_iter()
                .map(|(id, status, _)| {
                    let mut c = LiveChange::new("status", &l.id, &id, now);
                    c.status = status;
                    c
                })
                .collect(),
        );
        Ok(())
    }

    async fn after_write(&self) {
        if let Err(e) = self.relink().await {
            tracing::warn!(error = %e.message, "relinking signals failed");
        }
    }
}

type FeatureTuple = (
    String,
    String,
    String,
    String,
    String,
    String,
    String,
    String,
    Option<OffsetDateTime>,
    OffsetDateTime,
    bool,
    String,
);

fn split_feature(r: FeatureTuple) -> (String, RowTuple) {
    (
        r.0,
        (r.1, r.2, r.3, r.4, r.5, r.6, r.7, r.8, r.9, r.10, r.11),
    )
}

/// `{"aspect": "green", "slice": 0}`: the only live values the drawings read.
pub fn normalise_live(v: &Value) -> Result<Value, String> {
    let Value::Object(m) = v else {
        return Err(r#"a live value is an object such as {"aspect": "green", "slice": 0}"#.into());
    };
    let mut out = serde_json::Map::new();
    for (k, v) in m {
        match k.as_str() {
            "aspect" => match v.as_str() {
                Some(a @ ("green" | "amber" | "red" | "grey")) => {
                    out.insert(k.clone(), Value::String(a.into()));
                }
                _ => return Err("aspect is green, amber, red or grey".into()),
            },
            "slice" => match v.as_f64() {
                Some(f) if f.fract() == 0.0 && (-1.0..=63.0).contains(&f) => {
                    out.insert(k.clone(), json!(f as i64));
                }
                _ => return Err("slice is a whole number from -1 (every slice) to 63".into()),
            },
            other => {
                return Err(format!(
                    "a live value has only aspect and slice; {other:?} is not one of them"
                ));
            }
        }
    }
    Ok(Value::Object(out))
}

#[derive(Deserialize)]
struct DeviceLive {
    layer: String,
    #[serde(default, with = "time::serde::rfc3339::option")]
    at: Option<OffsetDateTime>,
    features: serde_json::Map<String, Value>,
}

impl MapsState {
    /// `<project>/<device>/maps/live` over MQTT: `{"layer", "at", "features"}` as
    /// `PATCH /v1/layers/{layer}/live` takes them, from a device of the project that owns the
    /// layer (a junction controller sending its aspects).
    pub fn on_device_live(&self, project: String, device: String, payload: Vec<u8>) {
        let Ok(msg) = serde_json::from_slice::<DeviceLive>(&payload) else {
            tracing::debug!(%project, %device, "maps/live: not {{layer, features}}");
            return;
        };
        let Some(l) = self.registry.get(&msg.layer) else {
            tracing::debug!(%project, %device, layer = %msg.layer, "maps/live: no such layer");
            return;
        };
        if self.owners.project_of(&l.owner).as_deref() != Some(project.as_str()) {
            tracing::debug!(%project, %device, layer = %msg.layer, "maps/live: not this project's layer");
            return;
        }
        let caller = Caller::Device {
            owner: l.owner.clone(),
            device,
        };
        let s = self.clone();
        tokio::spawn(async move {
            if let Err(e) = s.set_live(&caller, &msg.layer, msg.at, &msg.features).await {
                tracing::debug!(layer = %msg.layer, error = %e.message, "maps/live refused");
            }
        });
    }
}
