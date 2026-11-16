//! A typed client for Floor's API (the `client` feature): for tools, scripts and services that
//! talk to Floor over HTTPS. A framework backend reaches Floor through `Cx` instead.
//!
//! ```no_run
//! # async fn demo() -> floor::client::Result<()> {
//! use floor::client::{Client, ServiceToken};
//!
//! let url = "https://floor.inlights.ai";
//! let floor = Client::new(url)?.with_service_token(ServiceToken::new(url, "sl-backend", "…"));
//! let sl = floor.project("sl");
//! sl.kv().put_json("sites/lahore", &serde_json::json!({ "lights": 1200 }), Some(3600)).await?;
//! sl.messages()
//!     .send(&floor::api::SendMessage {
//!         to: "+923001234567".into(),
//!         template: Some("sl_fault_alert".into()),
//!         ..Default::default()
//!     })
//!     .await?;
//! # Ok(()) }
//! ```
//!
//! Request and response types are [`crate::api`]'s, the same ones floord answers with.

mod auth;
mod error;
mod project;
pub mod realtime;
mod transport;
pub mod webhooks;

pub use auth::{ServiceToken, TokenSource};
pub use error::{Error, Result};
pub use project::{Ai, Blobs, Devices, Jobs, Kv, KvValue, Media, Messages, Project, Realtime};
pub use transport::Client;

/// Re-exported so callers don't need their own `reqwest` for methods and headers.
pub use reqwest::{Method, StatusCode, header};
