//! Plate events from the gate's devices: a visit, the decision, the barrier, the lane card.

use floor::prelude::*;

use crate::channels::Lanes;
use crate::model::{LaneCard, PlateEvent, loose};

#[mqtt("+/events")]
pub async fn events(cx: Cx, msg: Mqtt<PlateEvent>) -> Result<()> {
    let e = msg.body;
    let mut tx = cx.db().begin().await?;
    // Delivery is at least once: an event seen before is done.
    let seen: Option<String> =
        sqlx::query_scalar("select action from edge_events where event_id = $1")
            .bind(&e.event_id)
            .fetch_optional(&mut *tx)
            .await?;
    if seen.is_some() {
        return Ok(());
    }
    let (org, direction, device): (String, String, String) =
        sqlx::query_as("select organization, direction, device from lanes where id = $1")
            .bind(e.lane_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| Error::bad_request(format!("lane {} doesn't exist", e.lane_id)))?;
    if device != msg.device {
        return Err(Error::bad_request(format!(
            "lane {} isn't on {}",
            e.lane_id, msg.device
        )));
    }
    // One event at a time per lane: pairing reads then writes.
    sqlx::query("select pg_advisory_xact_lock($1)")
        .bind(e.lane_id)
        .execute(&mut *tx)
        .await?;

    let vehicle: Option<(i64, bool)> = sqlx::query_as(
        "select id, allowed from vehicles where organization = $1 and plate_loose = $2",
    )
    .bind(&org)
    .bind(loose(&e.plate))
    .fetch_optional(&mut *tx)
    .await?;
    let vehicle_id = vehicle.map(|v| v.0);
    let visit: i64 = if direction == "in" {
        sqlx::query_scalar(
            "insert into visits (organization, lane_id, vehicle_id, plate, status, entry_at)
             values ($1, $2, $3, $4, 'inside', now()) returning id",
        )
        .bind(&org)
        .bind(e.lane_id)
        .bind(vehicle_id)
        .bind(&e.plate)
        .fetch_one(&mut *tx)
        .await?
    } else {
        let closed: Option<i64> = sqlx::query_scalar(
            "update visits set status = 'done', exit_at = now(), seen_at = now()
             where id = (select id from visits where vehicle_id = $1 and exit_at is null order by id desc limit 1)
             returning id",
        )
        .bind(vehicle_id)
        .fetch_optional(&mut *tx)
        .await?;
        match closed {
            Some(id) => id,
            None => {
                sqlx::query_scalar(
                    "insert into visits (organization, lane_id, vehicle_id, plate, status, exit_at)
                     values ($1, $2, $3, $4, 'exit_only', now()) returning id",
                )
                .bind(&org)
                .bind(e.lane_id)
                .bind(vehicle_id)
                .bind(&e.plate)
                .fetch_one(&mut *tx)
                .await?
            }
        }
    };
    let action = match vehicle {
        Some((_, true)) => "open",
        Some((_, false)) => "denied",
        None => "stranger",
    };
    sqlx::query(
        "insert into edge_events (event_id, lane_id, action, visit_id) values ($1, $2, $3, $4)",
    )
    .bind(&e.event_id)
    .bind(e.lane_id)
    .bind(action)
    .bind(visit)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    if action == "open" {
        cx.command(
            &device,
            "open_gate",
            &serde_json::json!({ "lane": e.lane_id, "event": e.event_id }),
        )
        .await?;
    }
    cx.publish(
        Lanes,
        &LaneCard {
            lane: e.lane_id,
            plate: e.plate,
            action: action.into(),
            visit,
        },
    )
    .await?;
    Ok(())
}
