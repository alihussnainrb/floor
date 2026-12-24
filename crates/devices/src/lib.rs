//! Floor devices module: one registry for every gateway, controller and edge box across your
//! products.
//!
//! A device generates its own P-256 key and claims with it, presenting a claim code or a
//! certificate chain to one of the project's CAs. An enrollment group admits it, or it waits in
//! quarantine for an operator (see [`provisioning`]). Admitted, it exchanges short assertions signed with its key for
//! 1-hour device tokens. floord's MQTT broker checks them itself; MediaMTX against Floor's JWKS; the
//! permissions inside them confine each device to `<project>/<hardware_id>`.
//!
//! Presence (online, last seen, connection history) and health come from floord's MQTT bridge.

pub mod addresses;
pub mod codes;
pub mod control;
pub mod geo;
mod geo_http;
pub mod http;
pub mod iot;
pub mod pki;
pub mod presence;
pub mod protocol;
pub mod provisioning;
pub mod query;
pub mod registry;
pub mod telemetry;
pub mod types;
