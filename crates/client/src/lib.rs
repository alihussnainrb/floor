//! Floor for Rust: a typed client for product backends, tools and the `floor` CLI.
//!
//! ```no_run
//! # async fn demo() -> floor_client::Result<()> {
//! use floor_client::{Client, ServiceToken};
//!
//! let url = "https://floor.inlights.ai";
//! let floor = Client::new(url)?.with_service_token(ServiceToken::new(url, "sl-backend", "…"));
//! let sl = floor.project("sl");
//! sl.kv().put_json("sites/lahore", &serde_json::json!({ "lights": 1200 }), Some(3600)).await?;
//! sl.messages()
//!     .send(&floor_api::SendMessage {
//!         to: "+923001234567".into(),
//!         template: Some("sl_fault_alert".into()),
//!         ..Default::default()
//!     })
//!     .await?;
//! # Ok(()) }
//! ```
//!
//! Request and response types come from `inlights-floor-api` (imported as `floor_api`), the
//! same crate floord answers with.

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
