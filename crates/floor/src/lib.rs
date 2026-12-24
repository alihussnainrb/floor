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
//! ├── Cargo.toml          floor = { package = "usefloor", version = "0.7" }; the same in build-dependencies with features = ["build"]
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
mod functions;
#[cfg(feature = "app")]
mod handler;
#[cfg(feature = "app")]
pub mod hooks;
#[cfg(feature = "app")]
mod limit;
#[cfg(feature = "app")]
mod logs;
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
pub use app::{App, Auth, Limits, Permissions, RouteFlags};
#[cfg(feature = "app")]
pub use cx::{Audit, Blob, BlobInfo, Cx, FloorApi, Lock, Media, RateLimit, Subscription};
#[cfg(feature = "app")]
pub use error::{DeviceRefusal, Error, OrNotFound, Result};
#[cfg(feature = "app")]
pub use handler::{
    Body, DeviceEvent, Event, FromRequest, FromTrigger, Headers, Input, Job, Mqtt, MqttBatch,
    MqttBatchRaw, MqttRaw, Multipart, Output, Part, Path, Query, RawQuery, Request, Stop,
};
#[cfg(feature = "app")]
pub use hooks::{RequestInfo, ResponseInfo};
#[cfg(feature = "app")]
pub use http::Method;
#[cfg(feature = "app")]
pub use limit::{Limit, Limited};
#[cfg(feature = "app")]
pub use link::{RealtimeMessage, User};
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
    pub use crate::{Access, Audit, Camera, Chat, ClaimCodes, Notification, Upload};
    pub use crate::{
        Body, Channel, Created, Cx, DeviceEvent, Error, Event, Headers, Job, Json, Limit, Limited,
        Mqtt, MqttBatch, MqttBatchRaw, MqttRaw, Multipart, NoContent, OrNotFound, Path, Query,
        RawQuery, RequestInfo, ResponseInfo, Result, Stop,
    };
    pub use floor_macros::{
        Type, after, background, before, cron, delete, device, event, every, get, job, mqtt, patch,
        post, put, ws,
    };
    pub use serde::{Deserialize, Serialize};
    /// The log: `tracing::warn!(device = %d, "late")`. A backend needs no `tracing` of its own.
    pub use tracing;
}

/// The handler attributes, as `floor::get` and so on (also in [`prelude`]).
#[cfg(feature = "app")]
pub use floor_macros::{
    Type, after, background, before, cron, delete, device, event, every, get, job, mqtt, patch,
    post, put, ws,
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
    /// Who may listen (`can = "lanes:read"`): users whose project roles allow it in
    /// `permissions.rs`, or whose role in their active organization does. `None`: every
    /// signed-in user of the project.
    const CAN: Option<&'static str> = None;
    /// `scope = org`: messages go out per organization ([`Cx::publish_in`]), and only that
    /// organization's members hear them. Listening needs an active organization.
    const ORG: bool = false;
}

/// Includes the app the build step generated: `pub fn app() -> floor::App` and the module tree.
#[macro_export]
macro_rules! app {
    () => {
        include!(concat!(env!("OUT_DIR"), "/floor_app.rs"));
    };
}

/// Declares a realtime channel: `floor::channel!(pub Lanes = "lanes", LaneCard);`, and who
/// may listen: `floor::channel!(pub Gates = "gates", GateEvent, can = "gates:read", scope = org);`
/// (see [`Channel::CAN`], [`Channel::ORG`]).
#[macro_export]
macro_rules! channel {
    ($vis:vis $name:ident = $chan:literal, $msg:ty $(, can = $can:literal)? $(, scope = $scope:ident)? $(,)?) => {
        #[derive(Clone, Copy, Debug)]
        $vis struct $name;
        impl $crate::Channel for $name {
            type Message = $msg;
            const NAME: &'static str = $chan;
            $(const CAN: Option<&'static str> = Some($can);)?
            $(const ORG: bool = $crate::__channel_scope!($scope);)?
        }
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __channel_scope {
    (org) => {
        true
    };
    (project) => {
        false
    };
}

/// Roles × resources × actions, once for the API (`#[get(can = "visits:read")]`, `cx.can`):
///
/// ```ignore
/// floor::permissions! {
///     visits: { read: [admin, guard], remark: [admin, guard] },
///     // A user may only on their own; a group admin only on their groups' (see `floor::Limit`).
///     vehicles: { read: [admin, guard, user(own)], edit: [admin, user(own), "group-admin"(group)] };
///     group = groups_of,
/// }
/// ```
///
/// A role whose name isn't a Rust word goes in quotes. `"org:technician"` is an organization role:
/// a deploy to production gives those what it says here, and shows who gets and loses what. `own` is the caller's own user id; any
/// other limit is an `async fn(Cx) -> Result<Vec<String>>` giving the keys the caller has.
#[macro_export]
macro_rules! permissions {
    (
        $($res:ident : { $($act:ident : [$($role:tt $(($($limit:ident),+ $(,)?))?),* $(,)?]),* $(,)? }),* $(,)?
        $(; $($name:ident = $keys:path),* $(,)?)?
    ) => {
        pub fn permissions() -> $crate::Permissions {
            #[allow(unused_mut)]
            let mut p = $crate::Permissions::default();
            $($(
                p.define(concat!(stringify!($res), ":", stringify!($act)));
                $(p.allow(
                    concat!(stringify!($res), ":", stringify!($act)),
                    $crate::__role!($role),
                    &[$($(stringify!($limit)),+)?],
                );)*
            )*)*
            $($(p.limit(stringify!($name), $keys);)*)?
            p
        }
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __role {
    ($role:ident) => {
        stringify!($role)
    };
    ($role:literal) => {
        $role
    };
}
