//! What a backend's calls do: Floor's modules, in process, for the backend's own project.

use std::future::Future;
use std::pin::Pin;

use floor_api::{Enqueue, SendCommand};
use floor_core::SecretBox;
use floor_link::{Call, Reply};
use serde_json::{Value, json};
use sqlx::PgPool;
use tokio::sync::mpsc;

use crate::Who;

pub type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The engine's view of the rest of floord (a fake one in tests).
pub trait Services: Send + Sync + 'static {
    fn call<'a>(&'a self, who: &'a Who, call: Call) -> BoxFut<'a, Result<Reply, String>>;
    /// Device events for `project` as they happen: (`online`, the hub's JSON). `None` when
    /// there's no realtime hub.
    fn device_events(&self, project: &str) -> Option<mpsc::UnboundedReceiver<(String, String)>>;
}

/// floord's modules.
pub struct FloorServices {
    pub db: PgPool,
    pub secrets: SecretBox,
    pub realtime: floor_realtime::RealtimeState,
    pub data: Option<floor_data::DataState>,
    pub jobs: Option<floor_jobs::JobsState>,
}

fn msg(e: floor_core::Error) -> String {
    match e {
        floor_core::Error::Internal(e) => {
            tracing::warn!(error = %e, "a backend's call failed");
            "internal error".into()
        }
        other => other.to_string(),
    }
}

fn json_arg(s: &str, what: &str) -> Result<Value, String> {
    serde_json::from_str(s).map_err(|e| format!("{what} isn't JSON: {e}"))
}

impl FloorServices {
    async fn run(&self, who: &Who, call: Call) -> Result<Reply, String> {
        let project = who.project.as_str();
        match call {
            Call::RealtimePublish { channel, json } => {
                if channel
                    .strip_prefix("app:")
                    .is_none_or(|n| n.is_empty() || n.len() > 100)
                {
                    return Err("backends publish on app:<name> channels".into());
                }
                let data = json_arg(&json, "the message")?;
                Ok(Reply::Delivered(
                    self.realtime.hub.publish(project, channel, data) as u32,
                ))
            }
            Call::MqttPublish {
                topic,
                payload,
                retain,
            } => {
                let topic = if topic.starts_with(&format!("{project}/")) {
                    topic
                } else {
                    format!("{project}/{topic}")
                };
                if !floor_mqtt::topic::valid_name(&topic) {
                    return Err(format!("{topic:?} isn't a topic name"));
                }
                self.realtime
                    .bridge
                    .publish_raw(&topic, &payload, retain)
                    .await
                    .map_err(msg)?;
                Ok(Reply::Done)
            }
            Call::DeviceCommand {
                device,
                name,
                args,
                timeout_secs,
            } => {
                let input = SendCommand {
                    name,
                    args: json_arg(&args, "the command's args")?,
                    timeout_secs,
                };
                let actor = format!("backend:{}", who.deployment.as_deref().unwrap_or(project));
                let (cmd, topic, message) = floor_devices::control::create_command(
                    &self.db, project, &device, input, &actor,
                )
                .await
                .map_err(msg)?;
                if let Err(e) = self.realtime.bridge.publish(&topic, &message, false).await {
                    let _ = floor_devices::control::mark_unsent(
                        &self.db,
                        cmd.id,
                        "not sent: Floor wasn't connected to the broker",
                    )
                    .await;
                    return Err(msg(e));
                }
                self.realtime.hub.publish(
                    project,
                    "devices".into(),
                    json!({ "type": "device.command", "command": cmd }),
                );
                Ok(Reply::Command {
                    id: cmd.id.to_string(),
                })
            }
            Call::KvGet { key } => {
                let data = self.data.as_ref().ok_or("KV isn't available")?;
                match floor_data::kv::get(data, project, &key).await {
                    Ok(e) => Ok(Reply::Value(Some(e.value))),
                    Err(floor_core::Error::NotFound(_)) => Ok(Reply::Value(None)),
                    Err(e) => Err(msg(e)),
                }
            }
            Call::KvSet {
                key,
                value,
                ttl_secs,
            } => {
                let data = self.data.as_ref().ok_or("KV isn't available")?;
                floor_data::kv::put(
                    data,
                    project,
                    &key,
                    &value,
                    None,
                    ttl_secs.map(|t| t.min(i64::MAX as u64) as i64),
                )
                .await
                .map_err(msg)?;
                Ok(Reply::Done)
            }
            Call::KvDelete { key } => {
                let data = self.data.as_ref().ok_or("KV isn't available")?;
                floor_data::kv::delete(data, project, &key)
                    .await
                    .map_err(msg)?;
                Ok(Reply::Done)
            }
            Call::Enqueue {
                queue,
                json,
                delay_secs,
            } => {
                let jobs = self.jobs.as_ref().ok_or("queues aren't available")?;
                let payload = json_arg(&json, "the payload")?;
                let e = floor_jobs::queues::enqueue(
                    jobs,
                    project,
                    &queue,
                    Enqueue {
                        payload,
                        delay_secs,
                        max_attempts: None,
                        dedupe_key: None,
                    },
                )
                .await
                .map_err(msg)?;
                Ok(Reply::Job {
                    id: e.job.id.to_string(),
                })
            }
            Call::Secret { name } => {
                let v = floor_core::secrets::reveal(&self.db, &self.secrets, who.project_id, &name)
                    .await
                    .map_err(msg)?;
                Ok(Reply::Text(v))
            }
        }
    }
}

impl Services for FloorServices {
    fn call<'a>(&'a self, who: &'a Who, call: Call) -> BoxFut<'a, Result<Reply, String>> {
        Box::pin(self.run(who, call))
    }

    fn device_events(&self, project: &str) -> Option<mpsc::UnboundedReceiver<(String, String)>> {
        let mut hub = self.realtime.hub.subscribe(project);
        let (tx, rx) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            loop {
                match hub.recv().await {
                    Ok(m) if m.channel == "devices" => {
                        let Some(kind) = m.data["type"]
                            .as_str()
                            .and_then(|t| t.strip_prefix("device."))
                        else {
                            continue;
                        };
                        if tx.send((kind.to_owned(), m.data.to_string())).is_err() {
                            break;
                        }
                    }
                    Ok(_) => {}
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                        tracing::warn!(missed = n, "the engine fell behind on device events");
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });
        Some(rx)
    }
}
