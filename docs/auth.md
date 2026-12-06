# Auth: each project's own users

Every project has its own users and decides how they sign in, as with Supabase Auth. A SAC
resident is SAC's user, not a Floor account. Floor's operators are apart, in the identity
module, and only they use Floor's own sign-in, for the console. The code is `crates/auth`, its
tables the `auth` schema (`migrations/20261119000001_auth.sql`), and its types are in
`floor::api` under "auth".

## Sign-in methods

Each method is off until the project turns it on (`PUT /v1/projects/{slug}/auth/settings`):

| Method | `methods.…` | Options |
|---|---|---|
| Email and password | `email_password` | `confirm_email` (a link before the first sign-in), `min_length` |
| Username and password | `username_password` | none: no email, an admin resets it |
| Email code or link | `email_code` | `send`: `code`, `link` or `both` |
| Phone code | `phone_code` | `channel`: `sms`, through the project's SMS provider. Turning it on is refused until the project has one. |

The auth API refuses a method that's off (403, "… isn't turned on for this project").

- **Sign-ups:** `invite` (the default: only invited people), `open`, or `domains` (anyone with an email at `signup_domains`). `signup_role` is the role a new account gets.
- **Sessions:**
  - `session_days`: how long a sign-in lasts while it's used;
  - `idle_minutes`: sign out after this long unused, or never;
  - `access_minutes`: an access token's life;
  - `single_session`: one device at a time;
  - `invite_days`: how long an invite lasts.

## The auth API

A project's apps call `/auth/v1/{project}/…` with its publishable key in an `apikey` header
(or `?apikey=`). Any origin may call it: it uses no cookies, and the key only names the project.

| Call | Does |
|---|---|
| `GET settings` | The methods that are on and the sign-up mode, for drawing the sign-in page |
| `POST signup` | An account. With a password, signs in (or sends a confirm link); without one, sends a code |
| `POST token` | `grant_type: password` (email or username) or `refresh_token`, and returns a session |
| `POST code` | Sends a code (or a link) to an email or phone. The answer is the same whether or not there's an account |
| `POST verify` | Takes a code with its email or phone, or a link's `token`, and returns a session |
| `POST recover` | Emails a reset link (the same answer for unknown emails) |
| `POST reset` | Takes the link's token and a new password, signs in, and ends the person's other sessions |
| `POST invite/accept` | Takes the invite's token, a password (when a password method is on) and a name, and returns a session |
| `GET user`, `PATCH user` | The signed-in person: their name, or a new password (the current one needed) |
| `POST logout` | This session, or `{ "scope": "all" }` |
| `GET .well-known/jwks.json` | The keys that sign the tokens |

**A session:**
- **The access token** is a Floor JWT: `aud` and `project` are the project, `roles` the person's role, `token_use: "access"`, `pool: "project"`, and `sid` the session. A backend reads it as before: `cx.user()`, `cx.can()`.
- **The refresh token** (`far_…`) rotates on each use. The one before it, used again, means a copy exists, so the session ends.

**Links** (confirm, reset, invite, magic link):
- They go to one of the project's redirect URLs, with the token in the fragment (`#type=reset&token=fal_…`), so no server log sees it.
- A link is used up only once everything it's for has checked out (a password long enough, for example), so a mistake doesn't burn it.

**Limits:**
- 30 calls a minute from one address.
- 3 codes or reset emails an hour per email or phone.
- A code works for 10 minutes, with 5 tries.
- 5 wrong passwords lock the account for 15 minutes (counted in the database).

## Messages

Codes, links and invites go through Floor's messages, in the project's name. Email goes through the project's email provider (or Floor's built-in email), phone codes by SMS through its SMS provider ([messaging.md](messaging.md)). A project's template named `auth_email_code`, `auth_phone_code`, `auth_confirm`, `auth_reset` or `auth_invite` is used when it has one, filled with `code`, `link`, `name` and `product`. Otherwise Floor sends its own wording.

## The console's API

Under `/v1/projects/{slug}/auth/…`, for operators:

| Call | Does |
|---|---|
| `GET/PUT settings` | The project's Auth settings |
| `GET users` | A page of users, filtered by `status` and searched with `q` |
| `POST users` | Makes a user: with a password, or invited by link (`send_invite`) |
| `GET/PATCH/DELETE users/{id}` | One user. Disabling them, or setting a password, ends their sessions |
| `POST users/{id}/sessions/end` | Ends that user's sessions |
| `POST users/{id}/reset` | Sends that user a reset link |
| `GET stats` | The Users page's numbers |
| `GET keys`, `POST keys/roll`, `PUT redirect-urls` | The publishable key and where people may be sent back |
| `GET events` | What happened, by user (kept 90 days) |

## A product's backend

`cx.grant`, `cx.person`, `cx.disable_person` and `cx.enable_person` work on the project's own
users (`floor_auth::backend`). A grant to an address the project lacks makes the account and an
invite link to the project's first redirect URL, which the backend sends; Floor sends nothing.
Taking a role away keeps the account and ends its sessions.

## Moving over

Migration `20261119000002_auth_move.sql` made everyone who had a project role through Floor's
own sign-in a user of that project: email, name, organization (its slug), role, status and
password hash kept, and their Floor id kept in the first of their projects (by slug), so a
backend's stored `sub` still names them. Those projects got email and password turned on and their
hostnames as redirect URLs. Invited people who hadn't set a password need a new invite. Their
Floor accounts stay as they were.

## On the product's own hostname

A deployed site's hostname passes `/auth/v1/<its project>/…` to the auth API, so an app on
`sac.example.com` signs in on its own origin. Another project's auth paths there are a 404.

## Not yet

- Google, Microsoft, Apple and other OpenID Connect providers.
- Taking away the old product sign-in through Floor's OpenID Connect pages, once products have moved.
- `@usefloor/floor-ui`, a drop-in sign-in form, comes later. Each product draws its own pages.
