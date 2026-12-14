//! Floor in one crate. Its features pick the part you need:
//!
//! | Feature | What | Who uses it |
//! |---|---|---|
//! | `app` (default) | the framework: a product backend as files, run by floord | product backends |
//! | `build` | [`build::generate`], for a backend's `build.rs` | product backends (build-dependency) |
//! | `client` | [`client`]: a typed client for Floor's API, and its types ([`api`]) | tools, scripts, services |
//! | `cli` | the `floor` command-line tool | `cargo install usefloor --features cli` |
//! | `link`, `api`, `bundle` | the link, the API's types, the .floor release file | floord itself |
//!
//! A backend:
//!
//! ```text
//! my-backend/
//! ├── Cargo.toml          floor = { package = "usefloor", version = "0.6" }; the same in build-dependencies with features = ["build"]
//! ├── build.rs            fn main() { floor::build::generate() }
//! ├── src/lib.rs          floor::app!();  (and the crate's own modules)
//! ├── src/main.rs         fn main() -> std::process::ExitCode { floor::run(my_backend::app()) }
//! ├── api/visits/index.rs #[get(can = "visits:read")] pub async fn get(cx: Cx, …) -> Result<Json<…>>
//! ├── on/mqtt/events.rs   #[mqtt("+/events")] pub async fn events(cx: Cx, msg: Mqtt<Event>) -> Result<()>
//! ├── jobs/sweep.rs       #[every("30s")] pub async fn sweep(cx: Cx) -> Result<()>
//! ├── permissions.rs      floor::permissions! { visits: { read: [admin, guard] } }
//! ├── channels.rs         floor::channel!(pub Lanes = "lanes", LaneCard);
//! └── db/migrations/      0001_init.sql …
//! ```
//!
//! Handlers are plain `async fn`s: `Cx` first, then extractors (`Json`, `Query`, `Path`,
//! `Body`, `Headers`) for routes, or the trigger (`Mqtt`, `MqttRaw`, `Job`, `DeviceEvent`) for
//! the rest. They return `Result`: a route's value becomes the response, a trigger's `Ok` acks
//! it.

#[cfg(feature = "api")]
pub mod api;
#[cfg(feature = "build")]
pub mod build;
#[cfg(feature = "bundle")]
pub mod bundle;
#[cfg(feature = "client")]
pub mod client;
#[cfg(feature = "link")]
pub mod link;

#[cfg(feature = "app")]
mod app;
#[cfg(feature = "app")]
mod codegen;
#[cfg(feature = "app")]
mod cx;
#[cfg(feature = "app")]
mod error;
#[cfg(feature = "app")]
mod handler;
#[cfg(feature = "app")]
pub mod migrate;
#[cfg(feature = "app")]
mod response;
#[cfg(feature = "app")]
mod runtime;
#[cfg(feature = "app")]
mod server;
#[cfg(feature = "app")]
pub mod services;
#[cfg(feature = "app")]
pub mod testing;
#[cfg(feature = "app")]
pub mod types;
#[cfg(feature = "app")]
pub mod ws;

// So the derive's `::floor::…` paths work inside this crate too.
#[cfg(feature = "app")]
extern crate self as floor;

#[cfg(feature = "app")]
pub use app::{App, Auth, Limits, Permissions};
#[cfg(feature = "app")]
pub use cx::{Cx, FloorApi, Media};
#[cfg(feature = "app")]
pub use error::{DeviceRefusal, Error, OrNotFound, Result};
#[cfg(feature = "app")]
pub use handler::{
    Body, DeviceEvent, Event, FromRequest, FromTrigger, Headers, Input, Job, Mqtt, MqttRaw,
    Multipart, Output, Part, Path, Query, RawQuery, Request, Stop,
};
#[cfg(feature = "app")]
pub use http::Method;
#[cfg(feature = "app")]
pub use link::User;
#[cfg(feature = "app")]
pub use response::{Created, IntoResponse, Json, NoContent, Response};
#[cfg(feature = "app")]
pub use server::run;
#[cfg(feature = "app")]
pub use services::{Access, Camera, Chat, ClaimCodes, Notification, Upload};
#[cfg(feature = "app")]
pub use types::Type;

/// What a handler file needs: `use floor::prelude::*;`.
#[cfg(feature = "app")]
pub mod prelude {
    pub use crate::ws::{Message, Socket, Upgrade};
    pub use crate::{Access, Camera, Chat, ClaimCodes, Notification, Upload};
    pub use crate::{
        Body, Channel, Created, Cx, DeviceEvent, Error, Event, Headers, Job, Json, Mqtt, MqttRaw,
        Multipart, NoContent, OrNotFound, Path, Query, RawQuery, Result, Stop,
    };
    pub use floor_macros::{
        Type, background, cron, delete, device, event, every, get, job, mqtt, patch, post, put, ws,
    };
    pub use serde::{Deserialize, Serialize};
}

/// The handler attributes, as `floor::get` and so on (also in [`prelude`]).
#[cfg(feature = "app")]
pub use floor_macros::{
    Type, background, cron, delete, device, event, every, get, job, mqtt, patch, post, put, ws,
};

// For the generated code and handler files.
#[cfg(feature = "app")]
#[doc(hidden)]
pub use serde;
#[cfg(feature = "app")]
pub use serde_json;
#[cfg(feature = "app")]
pub use sqlx;
/// For handlers' logs: `floor::tracing::info!(…)`, which `floor dev` and the journal show.
#[cfg(feature = "app")]
pub use tracing;

/// A realtime channel and the messages it carries: `floor::channel!(pub Lanes = "lanes", LaneCard)`
/// publishes on `app:lanes`.
#[cfg(feature = "app")]
pub trait Channel {
    type Message: serde::Serialize + types::Type;
    const NAME: &'static str;
}

/// Includes the app the build step generated: `pub fn app() -> floor::App` and the module tree.
#[macro_export]
macro_rules! app {
    () => {
        include!(concat!(env!("OUT_DIR"), "/floor_app.rs"));
    };
}

/// Declares a realtime channel: `floor::channel!(pub Lanes = "lanes", LaneCard);`.
#[macro_export]
macro_rules! channel {
    ($vis:vis $name:ident = $chan:literal, $msg:ty) => {
        #[derive(Clone, Copy, Debug)]
        $vis struct $name;
        impl $crate::Channel for $name {
            type Message = $msg;
            const NAME: &'static str = $chan;
        }
    };
}

/// Roles × resources × actions, once for the API (`#[get(can = "visits:read")]`, `cx.can`):
///
/// ```ignore
/// floor::permissions! {
///     visits: { read: [admin, guard], remark: [admin, guard] },
///     persons: { read: [admin, guard], write: [admin] },
/// }
/// ```
#[macro_export]
macro_rules! permissions {
    ($($res:ident : { $($act:ident : [$($role:ident),* $(,)?]),* $(,)? }),* $(,)?) => {
        pub fn permissions() -> $crate::Permissions {
            $crate::Permissions::new(&[
                $($( (concat!(stringify!($res), ":", stringify!($act)), &[$(stringify!($role)),*] as &[&str]) ),*),*
            ])
        }
    };
}
