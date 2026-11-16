//! Gate devices coming and going: remembered for the dashboard's status strip.

use floor::prelude::*;

#[device(online, offline)]
pub async fn presence(cx: Cx, ev: DeviceEvent) -> Result<()> {
    let Some(device) = ev.device else {
        return Ok(());
    };
    cx.kv_set_json(
        &format!("presence:{device}"),
        &serde_json::json!({ "state": ev.event }),
        None,
    )
    .await
}
