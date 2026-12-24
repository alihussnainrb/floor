//! A plate read: a visit, the decision, the barrier, the lane card, the receipt.

use floor::prelude::*;
use serde_json::json;
use sqlx::PgConnection;

use crate::channels::Lanes;
use crate::model::{LaneCard, PlateEvent, Receipt, loose};

#[derive(sqlx::FromRow)]
struct Lane {
    id: i32,
    organization: String,
    direction: String,
    device: String,
}

#[derive(sqlx::FromRow)]
struct Vehicle {
    id: i32,
    allowed: bool,
    owner_email: Option<String>,
}

#[mqtt("+/events")]
pub async fn events(cx: Cx, msg: Mqtt<PlateEvent>) -> Result<()> {
    let e = msg.body;
    let mut tx = cx.db().begin().await?;
    let lane: Lane =
        sqlx::query_as("select id, organization, direction, device from lanes where id = $1")
            .bind(e.lane_id)
            .fetch_optional(&mut *tx)
            .await?
            // A bad request isn't delivered again; any other error is.
            .ok_or_else(|| Error::bad_request(format!("lane {} doesn't exist", e.lane_id)))?;
    if lane.device != msg.device {
        let why = format!("lane {} isn't on {}", lane.id, msg.device);
        return Err(Error::bad_request(why));
    }
    let vehicle: Option<Vehicle> = sqlx::query_as(
        "select id, allowed, owner_email from vehicles
         where organization = $1 and plate_loose = $2",
    )
    .bind(&lane.organization)
    .bind(loose(&e.plate))
    .fetch_optional(&mut *tx)
    .await?;

    sqlx::query("insert into edge_events (event_id) values ($1) on conflict do nothing")
        .bind(&e.event_id)
        .execute(&mut *tx)
        .await?;
    let (visit, done): (Option<i32>, bool) = sqlx::query_as(
        "select visit_id, done_at is not null from edge_events where event_id = $1 for update",
    )
    .bind(&e.event_id)
    .fetch_one(&mut *tx)
    .await?;
    if done {
        return Ok(()); // seen before
    }
    let visit = match visit {
        // A try that failed after this transaction already has its visit.
        Some(v) => v,
        None => visited(&mut tx, &lane, &e.plate, vehicle.as_ref().map(|v| v.id)).await?,
    };
    sqlx::query("update edge_events set visit_id = $1 where event_id = $2")
        .bind(visit)
        .bind(&e.event_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    // What a transaction can't take back comes after it. If any of it fails, Floor delivers the
    // event again and it goes on from here.
    let open = vehicle.as_ref().is_some_and(|v| v.allowed);
    if open {
        let barrier = json!({ "lane": lane.id, "open": true });
        cx.mqtt_publish(&format!("{}/barrier", lane.device), barrier.to_string(), false)
            .await?;
    }
    let card = LaneCard {
        lane: lane.id,
        plate: e.plate,
        action: if open { "open" } else { "deny" }.into(),
        visit,
    };
    cx.publish_in(Lanes, &lane.organization, &card).await?;
    if lane.direction == "out"
        && let Some(to) = vehicle.and_then(|v| v.owner_email)
    {
        cx.enqueue("receipts", &Receipt { visit, to }).await?;
    }
    sqlx::query("update edge_events set done_at = now() where event_id = $1")
        .bind(&e.event_id)
        .execute(cx.db())
        .await?;
    Ok(())
}

/// Opens a visit on the way in, closes it on the way out; its id.
async fn visited(
    db: &mut PgConnection,
    lane: &Lane,
    plate: &str,
    vehicle: Option<i32>,
) -> Result<i32> {
    let inside = lane.direction == "in";
    if !inside {
        let closed: Option<i32> = sqlx::query_scalar(
            "update visits set status = 'done', exit_at = now()
             where id = (select id from visits where vehicle_id = $1 and exit_at is null
                         order by id desc limit 1 for update)
             returning id",
        )
        .bind(vehicle)
        .fetch_optional(&mut *db)
        .await?;
        if let Some(id) = closed {
            return Ok(id);
        }
    }
    let id = sqlx::query_scalar(
        "insert into visits (organization, lane_id, vehicle_id, plate, status, entry_at, exit_at)
         values ($1, $2, $3, $4, case when $5 then 'inside' else 'exit_only' end,
                 case when $5 then now() end, case when not $5 then now() end)
         returning id",
    )
    .bind(&lane.organization)
    .bind(lane.id)
    .bind(vehicle)
    .bind(plate)
    .bind(inside)
    .fetch_one(db)
    .await?;
    Ok(id)
}
