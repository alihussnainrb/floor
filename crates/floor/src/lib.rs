//! The Floor framework: a product's backend as files, run by floord (docs/framework.md).
//!
//! ```text
//! my-backend/
//! ├── Cargo.toml          floor, sqlx; [build-dependencies] floor-build
//! ├── build.rs            fn main() { floor_build::generate() }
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
//! Handlers are plain `async fn`s: `Cx` first, then extractors ([`Json`], [`Query`],
//! [`Path`], [`Body`], [`Headers`]) for routes, or the trigger ([`Mqtt`], [`MqttRaw`], [`Job`],
//! [`DeviceEvent`]) for the rest. They return [`Result`]: a route's value becomes the response,
//! a trigger's `Ok` acks it.

mod app;
mod codegen;
mod cx;
mod error;
mod handler;
pub mod migrate;
mod response;
mod runtime;
mod server;
pub mod services;
pub mod testing;
pub mod types;
pub mod ws;

// So the derive's `::floor::…` paths work inside this crate too.
extern crate self as floor;

pub use app::{App, Auth, Limits, Permissions};
pub use cx::{Cx, FloorApi};
pub use error::{Error, OrNotFound, Result};
pub use floor_link::User;
pub use handler::{
    Body, DeviceEvent, FromRequest, FromTrigger, Headers, Job, Mqtt, MqttRaw, Path, Query, Request,
    Stop,
};
pub use http::Method;
pub use response::{Created, IntoResponse, Json, NoContent, Response};
pub use server::run;
pub use services::{Chat, Notification, Upload};

/// What a handler file needs: `use floor::prelude::*;`.
pub mod prelude {
    pub use crate::ws::{Message, Socket};
    pub use crate::{
        Body, Channel, Created, Cx, DeviceEvent, Error, Headers, Job, Json, Mqtt, MqttRaw,
        NoContent, OrNotFound, Path, Query, Result, Stop,
    };
    pub use crate::{Chat, Notification, Upload};
    pub use floor_macros::{
        Type, background, cron, delete, device, every, get, job, mqtt, patch, post, put, ws,
    };
    pub use serde::{Deserialize, Serialize};
}

pub use floor_macros::{
    Type, background, delete, device, every, get, job, mqtt, patch, post, put, ws,
};
pub use handler::{Input, Output};
pub use types::Type;

// For the generated code and handler files.
#[doc(hidden)]
pub use serde;
pub use serde_json;
pub use sqlx;
/// For handlers' logs: `floor::tracing::info!(…)`, which `floor dev` and the journal show.
pub use tracing;

/// A realtime channel and the messages it carries: `floor::channel!(pub Lanes = "lanes", LaneCard)`
/// publishes on `app:lanes`.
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
