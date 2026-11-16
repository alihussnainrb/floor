//! POST /api/vehicles: an admin registers a vehicle.

use floor::prelude::*;

use crate::model::loose;

#[derive(Deserialize, Type)]
pub struct NewVehicle {
    plate: String,
    #[serde(default = "yes")]
    allowed: bool,
}

fn yes() -> bool {
    true
}

#[derive(Serialize, sqlx::FromRow, Type)]
pub struct Vehicle {
    id: i64,
    plate: String,
    allowed: bool,
}

// A plate and a few fields: a small body is enough, and a short time.
#[post(can = "vehicles:write", body = "16kb", timeout = "10s")]
pub async fn post(cx: Cx, Json(v): Json<NewVehicle>) -> Result<Created<Vehicle>> {
    if loose(&v.plate).len() < 3 {
        return Err(Error::bad_request("that isn't a plate"));
    }
    let vehicle: Vehicle = sqlx::query_as(
        "insert into vehicles (organization, plate, plate_loose, allowed) values ($1, $2, $3, $4)
         returning id, plate, allowed",
    )
    .bind(cx.org()?)
    .bind(&v.plate)
    .bind(loose(&v.plate))
    .bind(v.allowed)
    .fetch_one(cx.db())
    .await?;
    Ok(Created(vehicle))
}
