//! Floor devices module: one registry for every gateway, controller and edge box across InLights
//! products.
//!
//! A device generates its own P-256 key, claims with it (optionally presenting a pre-registered
//! claim code), waits for approval, then exchanges short assertions signed with its key for
//! 1-hour device tokens. EMQX and MediaMTX check those tokens against Floor's JWKS, and the
//! permissions inside them confine each device to `<project>/<hardware_id>`.

pub mod codes;
pub mod http;
pub mod protocol;
pub mod registry;
