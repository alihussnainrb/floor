+++
title = "Sign-in"
description = "Sign people in to a product's dashboard and apps with their InLights account, and check who's calling in the backend."
+++

This page sets up sign-in for SAC's dashboard and shows how the backend sees the person calling it. You'll define roles, invite a guard, register the dashboard, sign in with `@inlights/floor`, and guard routes by role. You need a backend and a dashboard (see [The dashboard's client](/docs/build/dashboard-client)).

Floor is a standard OpenID Connect provider, so products store no passwords. People have one InLights account across products, and a role in each project they may use.

- **Issuer:** `https://floor.inlights.ai`
- **Discovery:** `https://floor.inlights.ai/.well-known/openid-configuration`
- **Keys:** `https://floor.inlights.ai/.well-known/jwks.json` (ES256)

## 1. Define the project's roles

```bash
floor roles set sac "admin=Runs the site and its lanes" "guard=Works the gates"
floor roles list sac
```

`roles set` replaces the whole list; removing a role removes it from everyone who holds it. A person holds one role per project.

## 2. Give people access

```bash
floor orgs create gulberg-residency --name "Gulberg Residency"
floor invite --email imran@example.com --name "Imran Ali" --role sac:guard --org gulberg-residency
```

`floor invite` makes the account and prints a link where the person sets a password. People with no role in a project are refused on its sign-in page.

A product's own admin page can do the same from its backend with [`cx.grant`](/docs/reference/cx#cx-grant): it gives a role in its project, invites someone Floor doesn't know yet, or takes the role away.

**Organizations** group the people from one customer. A token carries the person's organization, and a backend keeps each customer's rows apart with it (`cx.org()`, below). In the console: **People** and **People › Organizations** under Floor itself, and the project's **Settings › Sign-in and access**.

## 3. Register the dashboard as a client

```bash
floor clients create sac sac-dashboard --name "SAC dashboard" --kind web \
  --redirect https://access-control.inlights.ai/auth/callback \
  --logout-redirect https://access-control.inlights.ai/
```

| Kind | For | Flow |
|---|---|---|
| `web` | browser dashboards | authorization code with PKCE, no secret |
| `native` | Expo and mobile apps | the same, and custom-scheme redirects (`inlights-sac://…`) |
| `service` | programs calling with their own identity | client credentials with a secret |

- **Redirects** match exactly. They must be https, except `http://localhost` and `127.0.0.1` for development.
- **Client ids are global.** Each environment is a project of its own, so the staging dashboard needs its own client (`sac-dashboard-staging`).

## 4. Sign in from the dashboard

`@inlights/floor` is on Floor's npm registry. Add an `.npmrc` to the repository once:

```ini
@inlights:registry=https://floor.inlights.ai/packages/npm/
//floor.inlights.ai/packages/npm/:_authToken=${FLOOR_TOKEN}
```

With `FLOOR_TOKEN` set to a Floor access token that can read packages (`floor tokens create "npm" --area packages`):

```bash
bun add @inlights/floor
```

Then sign in with `FloorSignIn`:

```ts
import { FloorSignIn, type Tokens } from '@inlights/floor'
import { configure } from './floor.gen'

const auth = new FloorSignIn({
  issuer: 'https://floor.inlights.ai',
  clientId: 'sac-dashboard',
  redirectUri: `${location.origin}/auth/callback`,
})

// The sign-in button:
await auth.signIn()

// On /auth/callback:
const tokens = await auth.handleRedirect()
localStorage.setItem('floor-tokens', JSON.stringify(tokens))

// Wherever the app starts: every API call gets a fresh access token.
const stored = (): Tokens | null => JSON.parse(localStorage.getItem('floor-tokens') ?? 'null')
configure({
  token: auth.tokenSource(stored()!, (t) => localStorage.setItem('floor-tokens', JSON.stringify(t)), {
    load: stored,
  }),
})
```

- **`signIn()`** sends the browser to Floor's sign-in page, or straight back if the person is already signed in to InLights in this browser. `signIn({ prompt: 'login' })` asks for the password anyway.
- **`handleRedirect()`** checks the answer and swaps the code for tokens: an access token and an ID token (15 minutes) and a refresh token (30 days).
- **`tokenSource()`** refreshes the access token a minute before it expires. Each refresh returns a new refresh token, and a refresh token used twice ends the sign-in, which is why it saves every new set and, with `load`, coordinates between tabs.
- **Signing out:** clear what you stored, then send the browser to `auth.logoutUrl({ returnTo: location.origin })` to end the InLights session too.

For a mobile app, register a `native` client and use any OIDC library (`expo-auth-session`) pointed at the discovery URL.

## 5. Decide who may call each route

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

## 6. Read the caller in a handler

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
| `user()` | the caller: `sub` (the user's id, stable; use it as a foreign key), `kind` (`user`, `service` or `device`), `roles`, `org`, `email`, `name`, `expires_at`. A 401 when nobody is signed in |
| `org()` | the caller's organization slug; a 403 when they aren't in one |
| `can("gates:open")` | whether the caller's roles allow it |
| `require("gates:open")` | a 403 unless they do |

Scope every query to the caller's organization, so one customer never sees another's visits:

```rust
let visits: Vec<Visit> = sqlx::query_as("select … from visits where organization = $1 order by id desc limit 50")
    .bind(cx.org()?)
    .fetch_all(cx.db())
    .await?;
```

## Service clients

A service client is a program that calls with its own identity: a reporting job, another product's backend, or your backend calling Floor's own HTTP API.

```bash
floor clients create sac sac-reports --name "SAC nightly reports" --kind service   # prints the secret once
```

It trades its id and secret for an access token:

```bash
curl -X POST https://floor.inlights.ai/oauth/token -u sac-reports:$SECRET -d grant_type=client_credentials
```

- **The token** lasts 15 minutes, has `sub: "client:sac-reports"` and `token_use: "service"`, and is for its project only.
- **It has no roles.** It passes `signed_in` routes, not `role` or `can` ones. Check `cx.user()?.kind == "service"` where it matters.
- **Its secret.** Store it as a project secret, never in the repository. `floor clients rotate-secret sac sac-reports` replaces it, and the old one stops working at once.
- **From TypeScript,** `serviceToken({ url, clientId, clientSecret })` from `@inlights/floor` fetches, caches and renews the token.

## Checking tokens outside a Floor backend

A Floor backend checks tokens for you. A server that isn't one can check them itself with `verifyToken`, against Floor's published keys (cached for an hour):

```ts
import { verifyToken } from '@inlights/floor'

const claims = await verifyToken(token, { issuer: 'https://floor.inlights.ai', project: 'sac' })
// claims.sub, claims.roles, claims.org, claims.email, claims.token_use
```

It checks the signature, issuer, expiry and project, and accepts only people's access tokens unless you pass `uses: ['access', 'service']`.

## Security notes

- PKCE (S256) is required for every sign-in.
- Disabling a person, or "Sign out all", ends their sessions and revokes every refresh token. Access tokens already issued expire within 15 minutes.
- The product still decides what each role may do with its data; Floor tells it who is calling and in which role.
