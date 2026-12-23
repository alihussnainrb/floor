---
title: "Testing"
description: "floor::testing::TestApp: a backend's handlers against a real Postgres and a fake Floor, with TestResponse and TestSocket."
---

`floor::testing` runs a backend's handlers in the test process: routes, WebSockets and
triggers, against a fresh Postgres database with the backend's migrations and a fake Floor that
records what the handlers asked of it. No server, no network. See also
[Testing](/docs/build/testing).

```rust
use floor::testing::TestApp;
use serde_json::json;

#[tokio::test]
async fn a_known_plate_opens_the_gate() {
    let t = TestApp::start(gate::app()).await;
    let admin = t.sign_in(&["admin"]);
    let r = t.post("/api/vehicles", Some(&admin), json!({ "plate": "LEB-4821" })).await;
    assert_eq!(r.status, 201);
    t.mqtt("gate-3/events", &json!({ "event_id": "e1", "lane_id": 1, "plate": "LEB-4821" }))
        .await
        .unwrap();
    assert_eq!(t.commands(), vec![("gate-3".into(), "open_gate".into())]);
    t.close().await;
}
```

`floor test` runs `cargo test` with the database set up for you.

## The module

| Item | |
|---|---|
| `TestApp` | a backend under test |
| `TestResponse` | a route's response |
| `TestSocket` | the caller's end of a WebSocket |
| `PROJECT: &str` | the project tests run as: `"test"` |
| `FakeFloor` | the fake Floor, `t.floor` |
| `Call` | one thing a handler asked of Floor, as `t.calls()` returns it |

## `TestApp`

### `TestApp::start`

```rust
pub async fn start(app: App) -> Self
```

Starts `app` with a fresh database and a fake Floor. It runs `app.check()` first, so a `can`
that `permissions.rs` doesn't define fails the test here. Panics with what's missing.

**The database** comes from `FLOOR_TEST_DATABASE_URL`, else `DATABASE_URL`: a Postgres server
where the test may create databases, such as `postgres://floor:floor@127.0.0.1:5432/postgres`.
Each `TestApp` creates its own database there (`floor_test_<id>`), applies the app's
migrations, and drops it on `close`. Tests can run in parallel.

| Migrations | Database URL set | What happens |
|---|---|---|
| yes | yes | a fresh database with the migrations |
| no | yes | a fresh, empty database |
| yes | no | panics: set `FLOOR_TEST_DATABASE_URL` |
| no | no | no database; `t.db()` and `cx.db()` panic |

### `t.db`

```rust
pub fn db(&self) -> &PgPool
```

The test database, to set up rows before a call or check them after. Panics when the test has
no database.

```rust
sqlx::query("insert into lanes (id, organization, direction, device) values (1, 'test-org', 'in', 'gate-3')")
    .execute(t.db())
    .await
    .unwrap();
```

### `t.close`

```rust
pub async fn close(self)
```

Drops the test database. Call it at the end of each test.

## Callers

### `t.sign_in`

```rust
pub fn sign_in(&self, roles: &[&str]) -> String
```

A bearer token for a new user with `roles`, in the organization `test-org`. Each call is a
different user.

### `t.sign_in_user`

```rust
pub fn sign_in_user(&self, id: &str, roles: &[&str]) -> String
```

The same for the user whose id is `id`: insert a record they own, then test that they reach it and nobody else's.

### `t.sign_in_device`

```rust
pub fn sign_in_device(&self, hardware_id: &str) -> String
```

A bearer token for the project's device `hardware_id`, as Floor's device protocol issues, for
routes marked `device`.

### `t.sign_in_as`

```rust
pub fn sign_in_as(&self, user: floor::User) -> String
```

A bearer token for exactly this caller: a service client, a user with no organization, a token
about to run out.

```rust
let token = t.sign_in_as(floor::User {
    sub: "client:reports".into(),
    kind: "service".into(),
    org: Some("test-org".into()),
    roles: vec!["reports".into()],
    expires_at: i64::MAX / 2,
    ..Default::default()
});
```

## Routes

### `t.get`

```rust
pub async fn get(&self, path: &str, token: Option<&str>) -> TestResponse
```

A GET. `path` may carry a query string: `/api/visits?limit=20`.

### `t.post`

```rust
pub async fn post(&self, path: &str, token: Option<&str>, json: serde_json::Value) -> TestResponse
```

A POST with a JSON body.

### `t.send`

```rust
pub async fn send(
    &self,
    method: Method,
    path_and_query: &str,
    token: Option<&str>,
    json: Option<serde_json::Value>,
) -> TestResponse
```

Any method, with or without a JSON body. `Method` is `floor::Method`.

```rust
let r = t.send(floor::Method::DELETE, "/api/vehicles/7", Some(&admin), None).await;
assert_eq!(r.status, 204);
```

### `t.send_with`

```rust
pub async fn send_with(
    &self,
    method: Method,
    path_and_query: &str,
    token: Option<&str>,
    extra: &[(&str, &str)],
    json: Option<serde_json::Value>,
) -> TestResponse
```

`send` with request headers (`If-None-Match`, …).

### `t.send_raw`

```rust
pub async fn send_raw(&self, method: Method, path_and_query: &str, token: Option<&str>, content_type: &str, body: impl Into<Bytes>) -> TestResponse
```

A request with any body: an image, a CSV, bytes from a device.

### `t.post_form`

```rust
pub async fn post_form(&self, path_and_query: &str, token: Option<&str>, parts: &[FormPart]) -> TestResponse
```

A `multipart/form-data` POST, as a browser's `FormData` sends it:

```rust
use floor::testing::FormPart;

let r = t.post_form("/api/vehicles/42/documents", Some(&token), &[
    FormPart::text("title", "Insurance"),
    FormPart::file("document", "policy.pdf", "application/pdf", b"%PDF-1.7 ..."),
]).await;
```

### `t.ws`

```rust
pub async fn ws(&self, path: &str, token: Option<&str>) -> Result<TestSocket, TestResponse>
```

Opens one of the backend's WebSockets as `token`'s holder, over an in-memory pipe. A refusal
(401, 403, 404) comes back as the response the caller would have got.

```rust
let mut s = t.ws("/api/live", Some(&guard)).await.unwrap();
s.send_text("refresh").await;
let inside = s.recv_json().await.unwrap();
assert!(t.ws("/api/live", None).await.is_err());
```

## Triggers

Each runs the trigger's handler and returns what its ack would say: `Ok(())`, or `Err` with
the error's message. A trigger with no handler is an `Err` too.

### `t.mqtt`

```rust
pub async fn mqtt(&self, topic: &str, body: &impl Serialize) -> Result<(), String>
```

An MQTT message on `topic`, inside the project: `gate-3/events` arrives as `test/gate-3/events`.
`body` is sent as JSON.

### `t.tick`

```rust
pub async fn tick(&self, name: &str) -> Result<(), String>
```

A tick, by its name: `ocr_sweep.sweep` for `jobs/ocr-sweep.rs`'s `sweep`. See
[Trigger names](/docs/reference/attributes#trigger-names).

### `t.cron`

```rust
pub async fn cron(&self, name: &str) -> Result<(), String>
```

A run of the `#[cron]` handler named `name` (`reports.nightly` for `jobs/reports.rs`'s
`nightly`), as Floor's cron would start it.

### `t.job`

```rust
pub async fn job(&self, queue: &str, body: &impl Serialize) -> Result<(), String>
```

A job on `queue` with `body`, as attempt 1. Jobs a handler enqueues with `cx.enqueue` are only
recorded; run them with `t.job`.

### `t.device`

```rust
pub async fn device(&self, event: &str, data: serde_json::Value) -> Result<(), String>
```

A device event (`online`, …) with the realtime hub's JSON. `DeviceEvent.device` comes from
`data["device"]`.

```rust
t.device("offline", json!({ "device": "gate-3" })).await.unwrap();
```

### `t.event`

```rust
pub async fn event(&self, kind: &str, data: serde_json::Value) -> Result<(), String>
```

One of the project's events, for `#[event]` handlers.

```rust
t.event("message.received", json!({ "from": "+923001234567", "text": "open gate-3" })).await.unwrap();
```

## The fake Floor

It answers every call a handler makes through `Cx`:

| Call | The fake |
|---|---|
| `publish`, `publish_to` | delivers to 1 listener |
| `mqtt_publish`, `delete_blob` | does nothing |
| `command` | returns an id, `cmd-<n>` |
| `kv_get`, `kv_set`, `kv_delete` | a map in memory (TTLs are ignored) |
| `enqueue`, `enqueue_after` | returns an id, `job-<n>`; the job doesn't run |
| `secret` | what `set_secret` set, else `None` |
| `notify` | returns the message as `queued` |
| `upload_url`, `download_url` | a URL on `blob.test` |
| `device_info` | what `add_device` added; an error for any other device |
| `devices`, `approve_device`, `revoke_device` | the devices `add_device` and `add_pending_device` added; approving changes `pending` to `active` |
| `claim_codes` | `count` codes, `TEST-<n>-<i>` |
| `cameras`, `open_lease`, `renew_lease`, `end_lease` | the cameras `add_camera` added; a lease with token `lease-token-<id>` and WHEP URLs on `media.test` |
| `grant` | remembers the role by email (see `t.access`); a new person gets an `invite_url` on `floor.test` |
| `person` | what `grant` gave: status `invited` and the role; `None` for anyone else |
| `register_camera`, `remove_camera` | adds or removes a camera in the list `cameras` gives |
| `claim_device` | like Floor: a new device is `active` with a `claim_code`, else `pending`; the same key again changes nothing; a revoked device that claims with a new key starts over; another key for a live device is a 409 |
| `device_token` | a token for an active device, read from the assertion's `iss` (`test/<hardware id>`), in a real ES256 JWT (its signature isn't checked) or as the bare string `"test/nano-9"`; typed refusals (`DeviceRefusal::Pending`, `Revoked`, `Unauthorized`) as Floor gives them |
| `disable_person`, `enable_person` | changes the status `person` reports; a 409 for someone still `invited` |
| `download_url`, `download_url_as` | a URL on `blob.test`; `t.calls()` shows the `filename` asked for |
| `set_device_config` | merges `set`, removes `remove`, returns the config |
| `chat` | the next `answer_chat` text, from model `fake` |
| `media().info`, `media().get` | the files `add_media` added; not found for any other id |

### `t.set_secret`

```rust
pub fn set_secret(&self, name: &str, value: &str)
```

What `cx.secret(name)` returns.

### `t.add_device`

```rust
pub fn add_device(&self, hardware_id: &str, health: serde_json::Value)
```

Adds a device for `cx.device_info`: online, active, with `health`.

### `t.add_pending_device`

```rust
pub fn add_pending_device(&self, hardware_id: &str)
```

Adds a device waiting for approval, for `cx.devices(Some("pending"))` and `cx.approve_device`.

### `t.revoke_device`

```rust
pub fn revoke_device(&self, hardware_id: &str)
```

Revokes a device, as an operator would.

### `t.set_person_status`

```rust
pub fn set_person_status(&self, email: &str, status: &str)
```

A person's status (`invited`, `active`, `disabled`) after `cx.grant`, as if they'd used their
invite link (`"active"`).

### `t.floor_unreachable`

```rust
pub fn floor_unreachable(&self, down: bool)
```

From now on every call to Floor fails as it does when Floor is down: `Error::Floor`, a 502.
`false` brings it back.

### `t.add_camera`

```rust
pub fn add_camera(&self, name: &str, label: &str)
```

Adds a live camera, for `cx.cameras` and `cx.open_lease`.

### `t.access`

```rust
pub fn access(&self, email: &str) -> Option<Option<String>>
```

A person's role in the project after `cx.grant`: `Some(Some(role))`, `Some(None)` once it was
taken away, `None` if they were never given one.

### `t.answer_chat`

```rust
pub fn answer_chat(&self, text: &str)
```

What the next `cx.chat` answers. Answers are used in order; once they run out, the answer is
empty.

### `t.add_media`

```rust
pub fn add_media(&self, mimetype: &str, filename: Option<&str>, bytes: &[u8]) -> String
```

Keeps a file as Floor keeps one that came with a WhatsApp message, and returns its id: put it
in a `message.received` event's `media.id` for `cx.media().get(id)` to read back. Any other id is
not found, as another project's file would be.

```rust
let id = t.add_media("text/csv", Some("guests.csv"), b"name,cnic\nAli,35202-1234567-1\n");
t.event("message.received", json!({ "from": "+923001234567", "type": "document",
    "text": "Friday", "caption": "Friday",
    "media": { "id": id, "mimetype": "text/csv", "filename": "guests.csv", "size": 31 } }))
    .await
    .unwrap();
```

## What the handlers asked

### `t.calls`

```rust
pub fn calls(&self) -> Vec<Call>
```

Everything the backend asked of Floor, in order. Token checks aren't included.

### `t.commands`

```rust
pub fn commands(&self) -> Vec<(String, String)>
```

The device commands sent: (device, command).

### `t.published`

```rust
pub fn published(&self) -> Vec<(String, serde_json::Value)>
```

What was published on realtime channels: (`app:<name>`, the message).

```rust
let (channel, card) = &t.published()[0];
assert_eq!(channel, "app:lanes");
assert_eq!(card["plate"], "LEB-4821");
```

### `t.sent`

```rust
pub fn sent(&self) -> Vec<Notification>
```

The messages the backend sent through `cx.notify`.

```rust
let sent = t.sent();
assert_eq!(sent[0].channel.as_deref(), Some("email"));
assert_eq!(sent[0].template.as_deref(), Some("visit-approved"));
```

## `TestResponse`

```rust
pub struct TestResponse {
    pub status: u16,
    /// Lower-case names.
    pub headers: Vec<(String, String)>,
    pub body: Bytes,
}
```

| Method | |
|---|---|
| `fn json<T: DeserializeOwned>(&self) -> T` | the body as JSON; panics with the body when it isn't `T` |
| `fn header(&self, name: &str) -> Option<&str>` | a response header, by name |
| `fn text(&self) -> String` | the body as text |

```rust
let r = t.get("/api/visits?limit=20", Some(&guard)).await;
assert_eq!(r.status, 200);
let page: serde_json::Value = r.json();
assert_eq!(page["items"][0]["plate"], "LEB-4821");
```

## `TestSocket`

```rust
pub struct TestSocket(/* private */);
```

The caller's end of a WebSocket in a test. Sending on a closed socket panics.

| Method | |
|---|---|
| `async fn send_text(&mut self, t: &str)` | sends a text message |
| `async fn send_json(&mut self, v: &impl Serialize)` | sends JSON as text |
| `async fn recv_text(&mut self) -> Option<String>` | the next message as text; `None` once the backend closed it |
| `async fn recv_json(&mut self) -> Option<serde_json::Value>` | the next message as JSON; panics when it isn't JSON |
| `async fn close(self)` | closes it |
