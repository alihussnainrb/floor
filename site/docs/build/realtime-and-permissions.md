---
title: "Realtime and permissions"
description: "Declare who may do what once in permissions.rs, check it on routes and in code, and publish typed realtime channels."
---

Two small files at the crate's root describe a backend to the outside: `permissions.rs` says which roles may do what, and `channels.rs` names the realtime channels it publishes on. Both reach the dashboard's TypeScript client too, so a typo in a permission or a channel's message type is a type error there.

## Roles come from Floor

A user's roles are their roles in the project, set in Floor: the project defines them, and each user holds one. Floor puts them in the user's access token, and the backend reads them from there.

```bash
floor roles set sac admin guard "resident=Lives on site"
floor invite --email guard@example.com --name "Gate 3 guard" --role sac:guard
```

See [Sign-in](/docs/services/sign-in) for users, organizations and service clients.

## `permissions.rs`

Name each action once, as `resource: { action: [roles] }`:

```rust
// permissions.rs
floor::permissions! {
    visits: { read: [admin, guard], remark: [admin, guard], reopen: [admin] },
    gates: { open: [admin, guard] },
    vehicles: { read: [admin, guard], write: [admin] },
}
```

That defines `visits:read`, `visits:remark`, `visits:reopen`, `gates:open`, `vehicles:read` and `vehicles:write`, and which roles have each. A role not listed doesn't have it. A role whose name has a `-` goes in quotes: `"group-admin"`.

With version 0.7 of the `floor` command line (not released yet), each deploy shows in its log what this file changes, such as `guard loses gates:open, 8 people`, and names a role the project doesn't have, such as a misspelt `gaurd`. A role inside a customer's organization is written `"org:guard"`: see [Organizations, roles and permissions](/docs/services/sign-in#organizations-roles-and-permissions).

## On a route: `can`

```rust
#[get(can = "visits:read")]
pub async fn get(cx: Cx, Query(page): Query<Page>) -> Result<Json<Visits>> {
    // only admins and guards get here
}
```

- **No token** is a 401. **A token without the permission** is a 403, `you may not visits:read`, before the handler runs.
- **A `can` that `permissions.rs` doesn't define** stops the backend at start, with the route and the missing permission, and fails its tests. A misspelt permission can't ship.
- **`role = "admin"`** and **`roles = "admin, guard"`** check roles directly, without `permissions.rs`. Prefer `can`: it keeps the decision in one file the dashboard shares.

WebSockets take the same options: `#[ws(can = "visits:read")]`.

## In code: `cx.can` and `cx.require`

When the decision depends on the data, check in the handler:

```rust
// api/visits/[id]/remarks.rs  →  POST /api/visits/{id}/remarks
#[post(can = "visits:remark")]
pub async fn post(cx: Cx, Path(id): Path<i64>, Json(r): Json<Remark>) -> Result<NoContent> {
    let visit = load(&cx, id).await?;
    // Guards remark on open visits; a closed one takes an admin.
    if visit.status == "done" && !cx.can("visits:reopen") {
        return Err(Error::forbidden("this visit is closed"));
    }
    // …
    Ok(NoContent)
}
```

- **`cx.can("gates:open")`** is `true` when the caller's roles allow it, `false` otherwise (and when nobody is signed in).
- **`cx.require("gates:open")?`** is a 403 unless they do.

## Limits: only their own records

Some rules aren't yes or no: a user may edit a vehicle, but only their own. Put the limit in brackets after the role. This needs version 0.7 of the `usefloor` crate, which isn't released yet.

```rust
// permissions.rs
floor::permissions! {
    vehicles: { read: [admin, guard, user(own)], edit: [admin, user(own)] },
    members: { manage: [admin, group_admin(group)] };
    group = groups_of,
}

/// The groups this person runs, from your own tables.
async fn groups_of(cx: floor::Cx) -> floor::Result<Vec<String>> {
    let me = cx.user()?.sub.clone();
    Ok(floor::sqlx::query_scalar("select id::text from groups where admin_id = $1::uuid")
        .bind(me)
        .fetch_all(cx.db())
        .await?)
}
```

- **`own`** is built in: the caller's user id.
- **Any other limit** is a function of yours, after the `;`. It gives the keys the caller has. Floor runs it only for a role that has the limit.
- **`user(own, group)`** is either one.

Say once which keys a record has:

```rust
impl Limited for Vehicle {
    fn limit_key(&self, limit: &str) -> Option<String> {
        match limit {
            "own" => Some(self.owner_id.to_string()),
            _ => None,
        }
    }
}
```

A handler takes the caller's `Limit` and checks the record with it:

```rust
#[patch(can = "vehicles:edit")]
pub async fn patch(cx: Cx, limit: Limit, Path(id): Path<Uuid>, Json(e): Json<Edit>) -> Result<NoContent> {
    let vehicle = load(&cx, id).await?;
    limit.check(&vehicle)?;          // 403 when it isn't theirs
    // …
}
```

A list asks the database for only the records inside it:

```rust
#[get(can = "vehicles:read")]
pub async fn get(cx: Cx, limit: Limit) -> Result<Json<Vec<Vehicle>>> {
    Ok(Json(sqlx::query_as("select * from vehicles where $1 or owner_id = any($2::uuid[])")
        .bind(limit.all())           // an admin: every record
        .bind(limit.keys("own"))
        .fetch_all(cx.db())
        .await?))
}
```

- **A handler that forgets it doesn't ship.** When a route's permission has a limited role and the handler doesn't take a `Limit`, the backend stops at start and its tests fail. Floor can't see whether you then use it, so test it with `t.sign_in_user(id, roles)`.
- **When a record changes hands,** check it before and after: `limit.check` on the edited vehicle keeps a user from giving theirs away.
- **`cx.can("vehicles:edit")`** is `false` for a role with a limit, because it can't do it to every record. Ask `cx.limit("vehicles:edit").await?` instead, in a WebSocket or a `signed_in` route too.
- **Realtime channels** can't use a limited permission: everyone on a channel hears every message.
- **A role in an organization** that has the permission has it without limits.

## Organizations

Permissions say what a role may do; they don't say whose data.

**If one organization uses the app,** there is nothing to do here. Leave organizations off and don't call `cx.org()`.

**If the app has many customers,** each is an organization, so filter by the caller's in every query:

```rust
.bind(cx.org()?)   // 403 when the caller isn't in an organization
```

## `channels.rs`

A channel is a name and the type of message it carries:

```rust
// channels.rs
floor::channel!(pub Lanes = "lanes", crate::model::LaneCard);
floor::channel!(pub PoleAlerts = "alerts", crate::model::PoleAlert);
```

```rust
// src/model.rs
#[derive(Debug, Clone, Serialize, Type)]
pub struct LaneCard {
    pub lane: i64,
    pub plate: String,
    pub action: String,
    pub visit: i64,
}
```

The message type needs `Serialize` and `floor::Type`. Publish from any handler:

```rust
use crate::channels::Lanes;

let listeners = cx.publish(Lanes, &LaneCard { lane: e.lane_id, plate: e.plate, action: action.into(), visit }).await?;
```

- **The channel is `app:<name>`** on the project's realtime hub: `Lanes` publishes on `app:lanes`.
- **`publish` returns** how many listeners got the message. Nobody listening isn't an error.
- **`cx.publish_to("lanes", &value)`** publishes without a declared channel, for a one-off. A declared channel is better: the dashboard gets its type.

## Who hears a channel

Any signed-in user of the project can listen on any of its `app:` channels, through Floor's realtime hub. Permissions and organizations don't filter them. So publish only what every user of the project may see.

With many customers, putting the organization in the name keeps each customer's dashboard to its own messages:

```rust
cx.publish_to(&format!("lanes.{org}"), &card).await?;
```

That sorts messages; it doesn't protect them, because a user who knows another channel's name can listen to it. Channel names are 1 to 64 characters of `a-z`, `0-9`, `.`, `_` and `-`.

For data only some roles may see, or that depends on the caller, use a [WebSocket](/docs/build/websockets) with `can`: it's checked per caller.

## In the dashboard

The generated client carries both files:

```ts
import { can, channels, listen } from './floor.gen'

if (can(user, 'gates:open')) showOpenButton()                       // 'gates:close' is a type error
listen(floor.realtime, channels.lanes, (card) => showCard(card.plate)) // card: LaneCard
```

`can` decides as the backend does, from the same table. When a role has a limit, the client also has `limitOf(user, 'vehicles:edit')`: `'all'`, the limits (`['own']`), or `[]` for none. `listen` takes `@usefloor/floor`'s `floor.realtime` or anything with the same `subscribe`. See [The dashboard client](/docs/build/dashboard-client).

## In tests

```rust
let guard = t.sign_in(&["guard"]);
assert_eq!(t.get("/api/visits", Some(&guard)).await.status, 200);
let resident = t.sign_in(&["resident"]);
assert_eq!(t.get("/api/visits", Some(&resident)).await.status, 403);

let published = t.published();               // (channel, message)
assert_eq!(published[0].0, "app:lanes");
assert_eq!(published[0].1["action"], "open");
```

See [Testing](/docs/build/testing).
