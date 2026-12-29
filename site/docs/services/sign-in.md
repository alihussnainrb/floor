---
title: "Sign-in"
description: "Give a product its own users and its own sign-in pages on Floor Auth, and check who's calling in the backend."
---

This page gives Oak, an example app that controls the gates of one site, its own users and sign-in, then shows how the backend sees the person calling it. You'll define roles, turn on the sign-in methods Oak wants, sign people in from Oak's own pages with `@usefloor/floor`, give people access, and guard routes by role. You need a backend and a dashboard (see [The dashboard's client](/docs/build/dashboard-client)).

**Each project has its own users.** An Oak user is Oak's alone: another product's users, and Floor's operators, are apart. The product draws its own sign-in pages in its own design; Floor Auth keeps the accounts, passwords, codes and sessions, and signs the tokens the backend checks.

## One organization, or many customers

Decide this first, because it decides which roles you use:

| Who uses the app | Roles | Whose data |
|---|---|---|
| **One organization:** a site, a school, a company | Each person has one role in the project (step 1). Leave organizations off | Everyone works on the same data |
| **Many customers:** each with its own people | Turn on [organizations](#organizations-roles-and-permissions). People have a role in each one they belong to | Filter every query by `cx.org()` |

Most apps are the first kind, and Oak is one until it sells to a second site. In both, `permissions.rs` in your code says what each project role may do. You can turn organizations on later: the project's roles keep working beside them.

## 1. Define the project's roles

```bash
floor roles set oak "admin=Runs the site and its lanes" "guard=Works the gates" "resident=Lives there"
floor roles list oak
```

`roles set` replaces the whole list. The console has the same list in **Auth › Roles and permissions**. When you take out a role that people hold, or that new sign-ups get, say which one they get instead: `floor roles set oak admin guard --move resident=guard`. Without that, nothing changes and Floor says how many people hold it. (`--move` comes with version 0.7 of the CLI, which isn't released yet; until then, use the console.) A user holds one role in the project, or none.

## 2. Turn on the ways people sign in

Every method is off until the project turns it on, in the console under the project's **Auth › Sign-in methods**:

| Method | People sign in with |
|---|---|
| Email and password | an email and a password; "Forgot password" emails a reset link. Optionally the email is confirmed first |
| Username and password | a name unique in the project, no email: good for people who share a device, like a shop's tablet. The password is reset from the console |
| Email code | a 6-digit code, a link to tap, or both, sent to their email |
| Phone code | a 6-digit code sent to their phone by SMS, through the project's SMS provider ([Messages](/docs/services/messages)) |

**Auth › Sign-ups and sessions** says who may make an account (only invited people, anyone, or anyone at given email domains), the role a new account gets, how long people stay signed in, and whether signing in on a new device signs them out elsewhere. **Auth › Messages** holds the wording of the emails and SMS, in English and Urdu, sent in the product's name through its own providers.

## 3. Get the key and the redirect URLs

**Auth › Keys and URLs** shows what the app needs:

- **The Auth URL,** `https://oak.floor.example/auth/v1/oak`: your project's own address, whether or not anything is deployed there. (`oak.floor.example` stands for it here. A project without one shows Floor's address, `https://app.usefloor.dev`, which works for every project.) A site on your own hostname answers the same paths too (`https://oak.example.com/auth/v1/oak/…`), so a dashboard deployed on Floor signs in on its own origin.
- **The publishable key,** `pk_oak_…`. It is safe in a browser or a phone app: it names the project and opens nothing by itself. Rolling it stops the old one at once.
- **Redirect URLs:** where links in emails (confirm, reset, invite, magic link) may send people back to. A URL ending in `*` allows anything under it. Anything else is refused. They must be https, except `http://localhost` and `127.0.0.1` for development, or an app's own scheme (`myapp://`).

## 4. Sign in from the product's own pages

`@usefloor/floor` is on npm:

```bash
bun add @usefloor/floor
```

Make one `auth` for the app:

```ts
import { createAuth } from '@usefloor/floor'
import { configure } from './floor.gen'

export const auth = createAuth({ url: location.origin, project: 'oak', key: 'pk_oak_…' })

// Every call to the backend carries a fresh access token.
configure({ token: () => auth.accessToken() })
```

Draw only the methods that are on, then sign in by whichever the person picks:

```ts
const { methods, signup } = await auth.settings()

await auth.signInWithPassword({ email, password })          // or { username, password }

await auth.sendCode({ email })                               // or { phone: '+923001234567' }
await auth.verifyCode({ email, code })

await auth.signUp({ email, password, name })                 // when sign-ups are open
await auth.resetPassword({ email })                          // "Forgot password"
```

**Links from emails** come back to a redirect URL with `#type=…&token=…` in the fragment. On that page:

```ts
const { link, session } = await auth.handleLink()
if (link?.type === 'reset') await auth.setPassword({ token: link.token, password })
if (link?.type === 'invite') await auth.acceptInvite({ token: link.token, password })
// A magic link or a confirm link has signed them in already: `session`.
```

Each link works once. `handleLink` takes a used one out of the address bar, so a reload is safe; if it throws, say so and offer to send another.

- **The session** is kept in `localStorage` (pass `storage` for something else, such as a phone app's store) and followed across tabs. `auth.accessToken()` refreshes it a minute before it runs out.
- **Refresh tokens rotate.** Each refresh returns a new one, and using an old one again ends the session. (Within 30 seconds it gets the same answer again, for two tabs refreshing together or an answer lost on a bad connection.)
- **`auth.onChange(session => …)`** hears every sign-in, refresh and sign-out; `auth.user()` and `auth.updateUser({ name, password, currentPassword })` read and change the signed-in person.
- **Signing out:** `auth.signOut()` ends this session; `auth.signOut({ scope: 'all' })` ends every one of theirs.
- **Refusals** are `FloorError`s: a wrong password is a 401, too many tries a 429, a method that's off a 403.

## 5. Give people access

In the console, **Auth › Users** lists the project's users: invite someone, change their role, disable them, end their sessions, or send them a password reset.

A product's own admin page does the same from its backend:

```rust
let a = cx.grant(Access::new("imran@example.com", "guard").name("Imran Ali").org("gulberg-residency")).await?;
if let Some(url) = a.invite_url {
    // Send it to them: it opens the product's own page with #type=invite, where they set a password.
}
cx.grant(Access::remove("imran@example.com")).await?;   // no role; their sessions end
cx.disable_person("imran@example.com").await?;          // can't sign in at all
```

Someone who already signed up with the email but never confirmed it gets a link too, and their role once they confirm: anyone can type somebody else's email.

See [`cx.grant`](/docs/reference/cx#cxgrant). If the app has many customers, **organizations** group each one's users. A token carries the organization's slug, and a backend keeps each customer's rows apart with it (`cx.org()`, below).

### Organizations, roles and permissions

This is for apps with many customers; skip it if one organization uses yours. Turn organizations on in **Auth › Roles and permissions** by choosing "Many customers" (or in **Auth › Organizations**), and call them what your product does (organization, team, workspace or company). People can belong to many, with one role in each. In **Auth › Roles and permissions** the project defines its roles (`admin` and `member` to start) and `feature:action` permissions such as `gates:open`, and gives each role a set. Floor's own `sys:…` permissions decide who may invite, change roles, rename the organization or verify its domains.

A change in the console reaches your backend within a minute, without a deploy. So the console shows who loses what before it saves, and keeps each change in the **Changes** tab, where you can undo it. When the app that's live was deployed with version 0.7 of the `floor` command line (not released yet), it also lists the routes that check a permission somebody is about to lose.

Or let your code say it, beside the project's own roles. Mark an organization role with `org:`, in quotes:

```rust
// permissions.rs
floor::permissions! {
    gates: { open: [admin, "org:admin", "org:guard"] },
}
```

From then on a deploy to production gives organization roles what the file says, and its page and log show who gets and loses what: `organization role guard loses gates:open, 8 people`. A deploy to an environment such as staging also shows what the same code would change in production. The console shows those permissions but doesn't change them; you still make, rename and remove roles there. A rollback brings the earlier permissions back. If you had set permissions in the console that differ from the code, they stay until you choose the code: **Auth › Roles and permissions**, **Where permissions are set**, **Change**. It shows first what the code would give and take. The same place moves them back to the console, where every role keeps what it has. This needs version 0.7 of the `floor` command line and of the `usefloor` crate, which isn't released yet. [Functions](/docs/build/functions) in TypeScript write it the same way in `permissions.ts`: `'gates:open': ['admin', 'org:guard']`.

From the app:

```ts
const mine = await auth.orgs()                          // each with the person's role and permissions
await auth.createOrg({ name: 'Gulberg Residency' })     // they're its admin
await auth.setActiveOrg('gulberg-residency')            // the access token now says so
auth.has({ permission: 'gates:open' })                  // for drawing the page
await auth.invite('gulberg-residency', { email: 'imran@example.com', role: 'guard' })

// On the page an invitation's email opens (#type=org_invite&token=…):
const { link } = await auth.handleLink()
if (link?.type === 'org_invite') await auth.acceptOrgInvitation({ token: link.token, password, name })
```

A session works in one organization at a time; a new sign-in starts in the one the person used last. Its token carries `org` (the slug), `org_id`, `org_role` and `org_permissions`, and a project that requires an organization marks a token without one `"pending": "choose_org"` (`auth.needsOrg()`). Organizations can also verify an email domain, so people who sign in with an address there are invited automatically. The details are in the [auth reference](https://github.com/alihussnainrb/floor/blob/main/docs/auth.md#organizations).

## 6. Decide who may call each route

Every route says who may call it, and the backend checks the token before the handler runs:

| Attribute | Lets in |
|---|---|
| `#[get(public)]` | anyone |
| `#[get(signed_in)]` | any valid Floor token for this project: a person's or a service client's |
| `#[get(role = "admin")]`, `#[get(roles = "admin, guard")]` | those roles |
| `#[get(can = "gates:open")]` | the roles `permissions.rs` allows for it |
| `#[post(device)]` | the project's devices ([Devices and MQTT](/docs/services/devices-and-mqtt)) |

`permissions.rs` names what each role may do:

```rust
floor::permissions! {
    visits: { read: [admin, guard], write: [admin, guard] },
    gates: { open: [admin, guard] },
    vehicles: { write: [admin] },
}
```

No token, or one Floor doesn't vouch for, is a 401. A valid token without the permission is a 403. A token for another project, including another environment of the same product, is refused. See [Realtime and permissions](/docs/build/realtime-and-permissions).

## 7. Read the caller in a handler

```rust
// api/me.rs  →  GET /api/me
use floor::prelude::*;

#[derive(Serialize, Type)]
pub struct Me {
    id: String,
    name: Option<String>,
    role: Option<String>,
    can_open_gates: bool,
}

#[get(signed_in)]
pub async fn get(cx: Cx) -> Result<Json<Me>> {
    let u = cx.user()?;
    Ok(Json(Me {
        id: u.sub.clone(),
        name: u.name.clone(),
        role: u.roles.first().cloned(),
        can_open_gates: cx.can("gates:open"),
    }))
}
```

| `cx.` | Gives |
|---|---|
| `user()` | the caller: `sub` (the user's id, stable; use it as a foreign key), `kind` (`user`, `service` or `device`), `roles`, `org`, `email`, `name`, `expires_at`, `org_id`, `org_role`, `org_permissions`, and `email_verified`. A 401 when nobody is signed in |
| `org()` | the caller's organization slug (their active one); a 403 when they aren't in one |
| `org_id()`, `org_role()`, `org_permissions()` | the active organization's id, the caller's role there and what it allows |
| `can("gates:open")` | whether the caller's roles allow it, or their role in the active organization does |
| `require("gates:open")` | a 403 unless they do |

If the app has many customers, scope every query to the caller's organization, so one customer never sees another's visits. An app for one organization doesn't: its people aren't in an organization, and `cx.org()` would answer 403.

```rust
let visits: Vec<Visit> = sqlx::query_as("select … from visits where organization = $1 order by id desc limit 50")
    .bind(cx.org()?)
    .fetch_all(cx.db())
    .await?;
```

Unless your project confirms emails before the first sign-in, `email` is only what the person typed. Check `email_verified` before you give anything to someone because of their address (a colleague's domain, an address on a list).

## Service clients

A service client is a program that calls with its own identity: a reporting job, another product's backend, or your backend calling Floor's own HTTP API. In the console it's a server key, under **Auth → Keys and URLs**.

```bash
floor clients create oak oak-reports --name "Oak nightly reports" --kind service   # prints the secret once
```

It trades its id and secret for an access token:

```bash
curl -X POST https://app.usefloor.dev/oauth/token -u oak-reports:$SECRET -d grant_type=client_credentials
```

- **The token** lasts 15 minutes, has `sub: "client:oak-reports"` and `token_use: "service"`, and is for its project only.
- **It has no roles.** It passes `signed_in` routes, not `role` or `can` ones. Check `cx.user()?.kind == "service"` where it matters.
- **Its secret.** Store it as a project secret, never in the repository. `floor clients rotate-secret oak oak-reports` replaces it, and the old one stops working at once.
- **From TypeScript,** `serviceToken({ url, clientId, clientSecret })` from `@usefloor/floor` fetches, caches and renews the token.

## Checking tokens outside a Floor backend

A Floor backend checks tokens for you. A server that isn't one can check them itself with `verifyToken`, against Floor's published keys (cached for an hour):

```ts
import { verifyToken } from '@usefloor/floor'

const claims = await verifyToken(token, { issuer: 'https://app.usefloor.dev', project: 'oak' })
// claims.sub, claims.roles, claims.org, claims.email, claims.email_verified, claims.token_use
```

It checks the signature, issuer, expiry and project, and accepts only people's access tokens unless you pass `uses: ['access', 'service']`.

## Security notes

- Passwords are stored as Argon2id hashes. Five wrong passwords lock the account for 15 minutes, and each address can be sent at most three codes or resets an hour.
- Codes are 6 digits, last 10 minutes and allow 5 tries. Links work once.
- Disabling a user, taking their role away, or "End sessions" ends their sessions and revokes every refresh token. Access tokens already issued expire within the project's access-token time (an hour unless it's changed).
- The product still decides what each role may do with its data; Floor tells it who is calling and in which role.
