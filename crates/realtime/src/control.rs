//! Device configuration and command routes, mounted by floord under `/v1` behind
//! `require_project_caller` (operators and the project's service tokens).

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, put};
use axum::{Extension, Json, Router};
use floor::api::{Command, Device, DeviceConfig, PatchConfig, SendCommand, SetDeviceOrg};
use floor_core::Result;
use floor_devices::control;
use floor_identity::Principal;
use serde::Deserialize;
use serde_json::json;

use crate::RealtimeState;

pub fn router(state: RealtimeState) -> Router {
    Router::new()
        .route(
            "/projects/{slug}/devices/{hw}/config",
            get(get_config).patch(patch_config),
        )
        .route(
            "/projects/{slug}/devices/{hw}/commands",
            get(list_commands).post(send_command),
        )
        .route("/projects/{slug}/devices/{hw}/org", put(put_org))
        .route(
            "/projects/{slug}/realtime/settings",
            get(get_settings).put(put_settings),
        )
        .with_state(state)
}

/// Puts a device in one of the project's Auth organizations, or takes it out (`{"org": null}`).
/// Its realtime messages follow at once.
async fn put_org(
    State(s): State<RealtimeState>,
    Extension(p): Extension<Principal>,
    Path((slug, hw)): Path<(String, String)>,
    Json(body): Json<SetDeviceOrg>,
) -> Result<Json<Device>> {
    Ok(Json(
        s.set_device_org(&slug, &hw, body.org.as_deref(), &p.actor())
            .await?,
    ))
}

#[derive(Debug, Deserialize)]
struct SettingsBody {
    device_channels: Option<String>,
    app_channels: Option<String>,
    /// The `app:` channels declared here, whole; left out, they stay as they are.
    channels: Option<Vec<crate::access::ChannelAccess>>,
}

async fn get_settings(
    State(s): State<RealtimeState>,
    Path(slug): Path<String>,
) -> Result<Json<crate::access::RealtimeSettings>> {
    Ok(Json(crate::access::settings(&s, &slug).await?))
}

async fn put_settings(
    State(s): State<RealtimeState>,
    Extension(p): Extension<Principal>,
    Path(slug): Path<String>,
    Json(body): Json<SettingsBody>,
) -> Result<Json<crate::access::RealtimeSettings>> {
    if let Some(channels) = &body.channels {
        crate::access::check_channels(channels)?;
    }
    let mut out = crate::access::set_settings(
        &s,
        &slug,
        body.device_channels.as_deref(),
        body.app_channels.as_deref(),
    )
    .await?;
    if let Some(channels) = &body.channels {
        out = crate::access::declare_channels(&s, &slug, channels).await?;
    }
    tracing::info!(project = %slug, actor = %p.actor(), device_channels = %out.device_channels, app_channels = %out.app_channels, channels = out.channels.len(), "realtime access changed");
    Ok(Json(out))
}

async fn get_config(
    State(s): State<RealtimeState>,
    Path((slug, hw)): Path<(String, String)>,
) -> Result<Json<DeviceConfig>> {
    Ok(Json(control::config(&s.identity.db, &slug, &hw).await?))
}

/// Saves the desired config and publishes it retained. If floord isn't connected to the broker
/// right now, it is published when the bridge reconnects.
async fn patch_config(
    State(s): State<RealtimeState>,
    Extension(p): Extension<Principal>,
    Path((slug, hw)): Path<(String, String)>,
    Json(body): Json<PatchConfig>,
) -> Result<Json<DeviceConfig>> {
    Ok(Json(
        s.patch_device_config(&slug, &hw, body, &p.actor()).await?,
    ))
}

impl RealtimeState {
    /// Puts a device in an organization of its project (id or slug), or takes it out: saved,
    /// and the hub tags its messages with the new one straight away.
    pub async fn set_device_org(
        &self,
        slug: &str,
        hw: &str,
        org: Option<&str>,
        actor: &str,
    ) -> Result<Device> {
        let id: uuid::Uuid = sqlx::query_scalar(
            "SELECT d.id FROM devices.devices d JOIN core.projects p ON p.id = d.project_id
              WHERE p.slug = $1 AND d.hardware_id = $2",
        )
        .bind(slug)
        .bind(hw)
        .fetch_optional(&self.identity.db)
        .await?
        .ok_or_else(|| floor_core::Error::not_found(format!("no device {hw:?} in {slug:?}")))?;
        let d = floor_devices::registry::set_org(&self.identity.db, id, org, actor).await?;
        let org_id = d.org_id.map(|o| o.to_string());
        self.hub.set_device_org(slug, hw, org_id.as_deref());
        Ok(d)
    }

    /// Change a device's desired config: saved, published retained on its config topic (or when
    /// the bridge reconnects), and announced on the project's `devices` channel.
    pub async fn patch_device_config(
        &self,
        slug: &str,
        hw: &str,
        patch: PatchConfig,
        actor: &str,
    ) -> Result<DeviceConfig> {
        control::patch_config(&self.identity.db, slug, hw, patch, actor).await?;
        // Two patches at once commit in order, but their publishes could land out of order and
        // leave the older config retained. Publish one at a time, and always what is newest now.
        let config = {
            let _one = self.config_publish.lock().await;
            let config = control::config(&self.identity.db, slug, hw).await?;
            let message = control::config_message(config.version, &config.desired);
            let topic = control::config_topic(slug, hw);
            if let Err(e) = self.bridge.publish(&topic, &message, true).await {
                tracing::warn!(%topic, error = %e, "desired config saved; it goes out when the bridge reconnects");
            }
            config
        };
        self.hub.publish(
            slug,
            "devices".into(),
            json!({ "type": "device.config", "device": hw, "version": config.version }),
        );
        Ok(config)
    }
}

#[derive(Debug, Deserialize)]
struct ListParams {
    limit: Option<i64>,
}

async fn list_commands(
    State(s): State<RealtimeState>,
    Path((slug, hw)): Path<(String, String)>,
    Query(q): Query<ListParams>,
) -> Result<Json<Vec<Command>>> {
    Ok(Json(
        control::commands(&s.identity.db, &slug, &hw, q.limit).await?,
    ))
}

/// Publishes the command; the answer arrives on the device's `cmd/ack` (watch the `devices`
/// realtime channel, or poll the command list).
async fn send_command(
    State(s): State<RealtimeState>,
    Extension(p): Extension<Principal>,
    Path((slug, hw)): Path<(String, String)>,
    Json(body): Json<SendCommand>,
) -> Result<(StatusCode, Json<Command>)> {
    let (cmd, topic, message) =
        control::create_command(&s.identity.db, &slug, &hw, body, &p.actor()).await?;
    if let Err(e) = s.bridge.publish(&topic, &message, false).await {
        control::mark_unsent(
            &s.identity.db,
            cmd.id,
            "not sent: Floor wasn't connected to the broker",
        )
        .await?;
        return Err(e);
    }
    s.hub.publish(
        &slug,
        "devices".into(),
        json!({ "type": "device.command", "command": cmd }),
    );
    Ok((StatusCode::ACCEPTED, Json(cmd)))
}
