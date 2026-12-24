//! What the handlers share.

use floor::prelude::*;

/// A plate read from a gate's camera, as its device publishes it.
#[derive(Debug, Deserialize)]
pub struct PlateEvent {
    pub event_id: String,
    pub lane_id: i32,
    pub plate: String,
}

/// What the dashboards' lane cards show.
#[derive(Debug, Serialize, Deserialize, Type)]
pub struct LaneCard {
    pub lane: i32,
    pub plate: String,
    /// `open` or `deny`.
    pub action: String,
    pub visit: i32,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Receipt {
    pub visit: i32,
    pub to: String,
}

#[derive(Debug, Serialize, sqlx::FromRow, Type)]
pub struct Visit {
    pub id: i32,
    pub lane_id: i32,
    pub plate: String,
    pub status: String,
}

/// `LEB-4821` and `leb 4821` are one vehicle: `LEB4821`.
pub fn loose(plate: &str) -> String {
    let kept = plate.chars().filter(char::is_ascii_alphanumeric);
    kept.map(|c| c.to_ascii_uppercase()).collect()
}
