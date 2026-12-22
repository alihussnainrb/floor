//! Floor's device SDK for Linux devices and gateways.
//!
//! It speaks the device side of Floor's protocol, so firmware gets it right without reading
//! the server:
//!
//! 1. **A key.** [`DeviceKey`]: a P-256 key the device makes on first boot and keeps. Floor
//!    only ever sees the public half.
//! 2. **Claim.** [`Device::claim`]: with a claim code from the label (or a factory certificate)
//!    the device is let in at once; without one it waits for an operator.
//! 3. **Token.** [`Device::token`]: an ES256 assertion signed with the key buys a one-hour
//!    device token, which is the MQTT password.
//! 4. **MQTT.** [`Device::connect`]: a [`Connection`] that subscribes to the device's commands,
//!    settings and release offers, renews the token five minutes before it ends, and connects
//!    again after a drop. Publish telemetry and health through it; answer [`Command`]s, report
//!    [`Desired`] settings and [`OtaOffer`] progress.
//!
//! A [`Gateway`] does all of this for several devices at once (nodes behind a radio, say),
//! each with its own identity.
//!
//! ```no_run
//! use floor_device::{Config, Device, DeviceKey, Event, OtaState};
//! use serde_json::json;
//!
//! #[tokio::main]
//! async fn main() -> floor_device::Result<()> {
//!     let (key, _) = DeviceKey::load_or_create("/var/lib/floor/device.key")?;
//!     let device = Device::new(
//!         Config::new("https://app.usefloor.dev", "sl", "SL-GW-0142")
//!             .claim_code("K4M7-77Q2-X9AB")
//!             .kind("sl-gateway")
//!             .firmware_version("3.0.11"),
//!         key,
//!     )?;
//!     let claim = device.claim().await?;
//!     println!("{:?}, key {}", claim.status, claim.key_fingerprint);
//!
//!     let mut conn = device.connect_when_approved().await?;
//!     while let Some(event) = conn.next().await {
//!         match event {
//!             Event::Connected => conn.telemetry(&json!({ "temp_c": 21.5 })).await?,
//!             Event::Command(cmd) if cmd.name == "relay.set" => cmd.ack(json!({ "on": true })).await?,
//!             Event::Command(cmd) => cmd.fail("unknown command").await?,
//!             Event::Config(desired) => desired.report_applied().await?,
//!             Event::Ota(Some(offer)) => offer.report(OtaState::Downloading(Some(0))).await?,
//!             _ => {}
//!         }
//!     }
//!     Ok(())
//! }
//! ```

mod clock;
mod config;
#[cfg(feature = "connect")]
mod connect;
mod connection;
mod device;
mod download;
mod error;
mod gateway;
mod key;
mod messages;
mod outbox;
mod spool;

pub use config::{Config, valid_hardware_id};
#[cfg(feature = "connect")]
pub use connect::{ConnectEvent, ConnectPolicy};
pub use connection::{Connection, Event, Publisher, QoS};
pub use device::{Claim, Device, Status, Token};
pub use error::{Error, Result};
pub use gateway::Gateway;
pub use key::DeviceKey;
pub use messages::{Command, Desired, OtaOffer, OtaState};
pub use outbox::{Outbox, OutboxStats};
/// The P-256 public key type, for [`OtaOffer::verify`].
pub use p256::ecdsa::VerifyingKey;
