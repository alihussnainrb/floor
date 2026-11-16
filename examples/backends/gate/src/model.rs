//! What the gate's handlers share.

use floor::prelude::*;

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, Type)]
pub struct Visit {
    pub id: i64,
    pub plate: String,
    pub vehicle_id: Option<i64>,
    pub lane_id: i64,
    pub status: String,
    pub entry_ms: Option<i64>,
    pub exit_ms: Option<i64>,
}

/// What the dashboards' lane cards show, on the `lanes` channel.
#[derive(Debug, Clone, Serialize, Type)]
pub struct LaneCard {
    pub lane: i64,
    pub plate: String,
    pub action: String,
    pub visit: i64,
}

/// A plate read from a gate's camera, as its device publishes it on `<device>/events`.
#[derive(Debug, Clone, Deserialize)]
pub struct PlateEvent {
    pub event_id: String,
    pub lane_id: i64,
    pub plate: String,
}

/// `LEB-4821` → `LEB4821`.
pub fn loose(plate: &str) -> String {
    plate
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

pub const VISIT_COLUMNS: &str = "id, plate, vehicle_id::int8 as vehicle_id, lane_id::int8 as lane_id, status,
    (extract(epoch from entry_at) * 1000)::int8 as entry_ms, (extract(epoch from exit_at) * 1000)::int8 as exit_ms";
