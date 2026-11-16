//! F0 spike: SAC's two paths as a wasm component. The same SQL and logic as the native backend;
//! the database is reached through the host's `sql` interface.

wit_bindgen::generate!({ world: "backend", path: "../wit" });

use exports::f0::spike::handler::{Guest, Request, Response};
use f0::spike::{floor, sql};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

const LIST: &str = "select v.id, v.status, v.plate,
  (extract(epoch from v.entry_at) * 1000)::int8 as entry_ms,
  (extract(epoch from v.exit_at) * 1000)::int8 as exit_ms,
  (extract(epoch from v.seen_at) * 1000)::int8 as seen_ms,
  ve.plate as vehicle, p.name as name, p.phone as phone, p.kind as kind,
  li.name as lane_in, g.name as gate
from visits v
left join vehicles ve on ve.id = v.vehicle_id
left join persons p on p.id = v.person_id
left join lanes li on li.id = v.lane_in
left join gates g on g.id = li.gate_id
where v.organization_id = $1 and ($2::int8 is null or v.id < $2::int8)
order by v.id desc
limit $3";
const COUNT: &str = "select count(*)::int8 as total from visits where organization_id = $1";
const SEEN: &str = "select action, visit_id from edge_events where event_id = $1";
const LANE: &str = "select l.id::int8 as id, l.direction, l.device, g.organization_id::int8 as organization_id
from lanes l join gates g on g.id = l.gate_id where l.id = $1";
const LOCK: &str = "select pg_advisory_xact_lock($1)";
const EXACT: &str = "select id::int8 as id, person_id::int8 as person_id, allowed from vehicles
where organization_id = $1 and plate_loose = $2 limit 1";
const FUZZY: &str = "select id::int8 as id, person_id::int8 as person_id, allowed from vehicles
where organization_id = $1 and plate_loose % $2 order by similarity(plate_loose, $2) desc limit 1";
const ENTER: &str = "insert into visits (organization_id, vehicle_id, person_id, plate, lane_in, entry_at, seen_at, status)
values ($1, $2, $3, $4, $5, now(), now(), 'inside') returning id";
const LEAVE: &str = "update visits set exit_at = now(), lane_out = $2, seen_at = now(), status = 'done'
where id = (select id from visits where vehicle_id = $1 and exit_at is null order by id desc limit 1) returning id";
const EXIT_ONLY: &str = "insert into visits (organization_id, vehicle_id, person_id, plate, lane_out, exit_at, seen_at, status)
values ($1, $2, $3, $4, $5, now(), now(), 'exit_only') returning id";
const LOG: &str = "insert into edge_events (event_id, lane_id, plate, conf, action, visit_id) values ($1, $2, $3, $4, $5, $6)";

#[derive(Deserialize, Serialize)]
struct Item {
    id: i64,
    status: String,
    plate: Option<String>,
    entry_ms: Option<i64>,
    exit_ms: Option<i64>,
    seen_ms: i64,
    vehicle: Option<String>,
    name: Option<String>,
    phone: Option<String>,
    kind: Option<String>,
    lane_in: Option<String>,
    gate: Option<String>,
}

#[derive(Deserialize)]
struct EdgeEvent {
    event_id: String,
    lane_id: i64,
    device: String,
    plate: String,
    conf: f64,
}

#[derive(Deserialize)]
struct Lane {
    id: i64,
    direction: String,
    device: String,
    organization_id: i64,
}

#[derive(Deserialize)]
struct Vehicle {
    id: i64,
    person_id: Option<i64>,
    allowed: bool,
}

#[derive(Deserialize)]
struct Id {
    id: i64,
}

fn rows<T: DeserializeOwned>(q: &str, params: Value) -> Result<Vec<T>, String> {
    let s = sql::query(q, &params.to_string())?;
    serde_json::from_str(&s).map_err(|e| e.to_string())
}

fn one<T: DeserializeOwned>(q: &str, params: Value) -> Result<Option<T>, String> {
    Ok(rows::<T>(q, params)?.into_iter().next())
}

fn call(svc: &str, method: &str, args: Value) -> Result<(), String> {
    floor::call(svc, method, &args.to_string()).map(|_| ())
}

struct Backend;

impl Guest for Backend {
    fn http(req: Request) -> Response {
        match req.path.as_str() {
            "/health" => Response { status: 200, body: "ok".into() },
            "/api/visits" => {
                let mut limit = 50i64;
                let mut before: Option<i64> = None;
                for (k, v) in req.query.split('&').filter_map(|kv| kv.split_once('=')) {
                    match k {
                        "limit" => limit = v.parse().unwrap_or(50).clamp(1, 200),
                        "before" => before = v.parse().ok(),
                        _ => {}
                    }
                }
                match list(req.org, before, limit) {
                    Ok(v) => Response { status: 200, body: v.to_string() },
                    Err(e) => Response { status: 500, body: e },
                }
            }
            _ => Response { status: 404, body: "not found".into() },
        }
    }

    fn trigger(_topic: String, body: String) -> Result<(), String> {
        let r = on_event(&body);
        if r.is_err() {
            let _ = sql::rollback();
        }
        r
    }
}

export!(Backend);

fn list(org: i64, before: Option<i64>, limit: i64) -> Result<Value, String> {
    let items: Vec<Item> = rows(LIST, json!([org, before, limit]))?;
    #[derive(Deserialize)]
    struct Total {
        total: i64,
    }
    let total = one::<Total>(COUNT, json!([org]))?.map(|t| t.total).unwrap_or(0);
    let next = items.last().map(|i| i.id);
    Ok(json!({ "items": items, "total": total, "next": next }))
}

fn on_event(body: &str) -> Result<(), String> {
    let e: EdgeEvent = serde_json::from_str(body).map_err(|e| e.to_string())?;
    if !rows::<Value>(SEEN, json!([e.event_id]))?.is_empty() {
        return Ok(());
    }
    let lane = one::<Lane>(LANE, json!([e.lane_id]))?.ok_or("unknown lane")?;
    if lane.device != e.device {
        return Err("lane is not configured for this device".into());
    }
    let loose: String = e.plate.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_uppercase()).collect();

    sql::begin()?;
    rows::<Value>(LOCK, json!([lane.id]))?;
    if !rows::<Value>(SEEN, json!([e.event_id]))?.is_empty() {
        sql::rollback()?;
        return Ok(());
    }
    let mut vehicle = one::<Vehicle>(EXACT, json!([lane.organization_id, loose]))?;
    if vehicle.is_none() {
        vehicle = one::<Vehicle>(FUZZY, json!([lane.organization_id, loose]))?;
    }
    let vehicle_id = vehicle.as_ref().map(|v| v.id);
    let person_id = vehicle.as_ref().and_then(|v| v.person_id);
    let visit_id = if lane.direction == "in" {
        one::<Id>(ENTER, json!([lane.organization_id, vehicle_id, person_id, e.plate, lane.id]))?.ok_or("no visit")?.id
    } else {
        let closed = match vehicle_id {
            Some(v) => one::<Id>(LEAVE, json!([v, lane.id]))?,
            None => None,
        };
        match closed {
            Some(c) => c.id,
            None => one::<Id>(EXIT_ONLY, json!([lane.organization_id, vehicle_id, person_id, e.plate, lane.id]))?.ok_or("no visit")?.id,
        }
    };
    let action = match &vehicle {
        Some(v) if v.allowed => "open",
        Some(_) => "denied",
        None => "stranger",
    };
    rows::<Value>(LOG, json!([e.event_id, lane.id, e.plate, e.conf, action, visit_id]))?;
    sql::commit()?;

    if action == "open" {
        call("devices", "command", json!({ "device": lane.device, "command": "open_gate", "lane": lane.id, "event_id": e.event_id }))?;
    }
    call("realtime", "publish", json!({ "channel": "app:lanes", "data": { "lane": lane.id, "visit": visit_id, "plate": e.plate, "action": action } }))
}
