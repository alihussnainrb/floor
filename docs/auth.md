# Auth: each project's own users

Every project has its own users and decides how they sign in, as with Supabase Auth. An Oak
resident is Oak's user, not a Floor account. Floor's operators are apart, in the identity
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

- **Sign-ups:** `invite` (the default: only invited people), `open`, or `domains` (anyone with an email at `signup_domains`; with passwords on, `confirm_email` has to be on too, or anyone could claim an address there). `signup_role` is the role a new account gets.
- **Sessions:**
  - `session_days`: how long a sign-in lasts while it's used;
  - `idle_minutes`: sign out after this long unused, or never;
  - `access_minutes`: an access token's life;
  - `single_session`: one device at a time;
  - `invite_days`: how long an invite lasts.

## The auth API

A project's apps call `/auth/v1/{project}/…` with its publishable key in an `apikey` header
(or `?apikey=`). Any origin may call it: it uses no cookies, and the key only names the project.
A missing or wrong key answers 401 with the code `wrong_key`, so an app still open with a key
that was rolled since keeps its session (a 401 `unauthorized` means signed out).

| Call | Does |
|---|---|
| `GET settings` | The methods that are on and the sign-up mode, for drawing the sign-in page |
| `POST signup` | An account. With a password, signs in (or sends a confirm link); without one, sends a code |
| `POST token` | `grant_type: password` (email or username) or `refresh_token`, and returns a session |
| `POST code` | Sends a code (or a link) to an email or phone. The answer is the same whether or not there's an account. With the person's access token and the phone number they gave at sign-up, the code confirms the number |
| `POST verify` | Takes a code with its email or phone, or a link's `token`, and returns a session. A code that was asked for signed in needs the access token here too |
| `POST recover` | Emails a reset link (the same answer for unknown emails) |
| `POST reset` | Takes the link's token and a new password, signs in, and ends the person's other sessions |
| `POST invite/accept` | Takes the invite's token, a password (when a password method is on) and a name, and returns a session |
| `GET user`, `PATCH user` | The signed-in person: their name, or a new password (the current one needed) |
| `POST logout` | This session, or `{ "scope": "all" }` |
| `GET .well-known/jwks.json` | The keys that sign the tokens |

**A session:**
- **The access token** is a Floor JWT: `aud` and `project` are the project, `roles` the person's role, `token_use: "access"`, `pool: "project"`, and `sid` the session. `email_verified` and `phone_number_verified` say whether the person showed that the `email` and the `phone` beside them are theirs. A backend reads it as before: `cx.user()`, `cx.can()`.
- **The refresh token** (`far_…`) rotates on each use. The one before it, used again, means a copy exists, so the session ends. For 30 seconds after a refresh it still gets the current one instead: that's two tabs refreshing together, or a phone that lost the answer and asked again.

**Links** (confirm, reset, invite, magic link):
- They go to one of the project's redirect URLs, with the token in the fragment (`#type=reset&token=fal_…`), so no server log sees it.
- A link is used up only once everything it's for has checked out (a password long enough, for example), so a mistake doesn't burn it.

**An address someone else signed up with:** a sign-up's password isn't trusted until its email or phone is confirmed. When the first proof is a sign-in code, a magic link or an organization's invitation, the password set before it is removed and the account's sessions end, because whoever set it may not own the address. The person can choose a password of their own then (`PATCH user`). It shows as `password_removed` in the project's Auth events. A confirm link keeps the password: it went out with that sign-up.

- **An email that isn't confirmed** is only what someone typed, and with `confirm_email` off they're signed in with it. Don't give rights by it: check `email_verified` (`cx.user()?.email_verified`). A backend's grant waits for the proof by itself (below).
- **A phone number beside an email** is a claim until a code confirms it (`phone_confirmed`). It signs nobody in and stops nobody: the number's owner signs in by phone code to an account of their own. The person who gave it confirms it while signed in, once their email is confirmed: `POST code`, then `POST verify`, with the access token (`auth.sendCode` and `auth.verifyCode` send it).

**Limits:**
- 30 calls a minute from one address, as Floor's gateway sees it.
- 3 codes or reset emails an hour per email or phone.
- A code works for 10 minutes, with 5 tries.
- 5 wrong passwords lock the account for 15 minutes (counted in the database). After that the count
  starts again.

## Messages

Codes, links and invites go through Floor's messages, in the project's name. Email goes through the project's email provider (or Floor's built-in email), phone codes by SMS through its SMS provider ([messaging.md](messaging.md)). A project's template named `auth_email_code`, `auth_phone_code`, `auth_confirm`, `auth_reset`, `auth_invite`, `auth_org_invite` or `auth_domain_code` is used when it has one, filled with `code`, `link`, `name`, `product` and `org` (the organization's name). Otherwise Floor sends its own wording.

## Organizations

For apps with many customers. An app one organization uses leaves them off: each person has one
project role, `permissions.rs` says what it may do, and Auth › Roles and permissions shows only that.

People belong to many organizations, with one role in each, as with Clerk's organizations
(`crates/auth/src/orgs.rs`, `migrations/20261211000001_auth_orgs.sql`). There is one level:
no teams inside an organization. A project turns them on in `settings.orgs` and picks what its
apps call them (`noun`: `organization`, `team`, `workspace` or `company`); the API always says
`orgs`.

| `orgs.…` | Default | Does |
|---|---|---|
| `on` | off | Off hides organizations from the auth API and tokens; nothing is deleted |
| `allow_create` | on | Signed-in people may make organizations from the app |
| `max_created` | 5 | How many one person may make (`null`: no limit) |
| `max_members` | none | Members an organization may have; an organization's own `max_members` wins |
| `creator_role` | `admin` | What whoever makes one gets. It must allow managing members and deleting the organization |
| `default_role` | `member` | What invitations start with, and what people joining through a domain get |
| `required` | off | Someone with no active organization gets `"pending": "choose_org"` in their token |
| `domains` | on | Organizations may verify email domains |
| `permissions_from` | unset | Who says what organization roles may do once the app's code names them: `code` or `console` (below) |

**Roles and permissions.** The project defines its roles (up to 20; `admin` and `member` to
start) and `feature:action` permissions, and gives each role a set. Floor's own permissions,
`sys:…`, guard the organization API:

| Permission | Lets a member |
|---|---|
| `sys:profile:manage` | Rename the organization, change its slug and image |
| `sys:profile:delete` | Delete it |
| `sys:members:read` | See its members |
| `sys:members:manage` | Invite, change roles, take people out, see invitations |
| `sys:domains:read` | See its domains |
| `sys:domains:manage` | Add, verify and remove domains |

**Changes to what a role may do** are kept (`auth.role_changes`): who, when, what each role gained
and lost, and how many people held it. `GET …/auth/role-changes` lists them, and
`POST …/auth/role-changes/{id}/undo` takes one back, keeping what came after it; a deleted
permission is made again for the roles that had it. The console asks before it saves, naming who
loses what. A Floor backend reads what the caller's organization role allows from Floor, not from
the token, so a change or an undo reaches it within a minute. The browser, and a server that checks
tokens itself, see it with the next token.

**From the app's code.** `permissions.rs` and `permissions.ts` can name organization roles beside
the project's own: `gates: { open: [admin, "org:guard"] }`, `'gates:open': ['admin', 'org:guard']`.
The mark keeps an organization's `admin`, whom a customer chose, apart from the app's. The release
that serves production then decides (`crates/auth/src/code.rs`):

- As it goes live, each organization role gets the permissions the code gives it and loses the
  others, as one recorded change that carries the release. A rollback does the same with the
  earlier release's. Several targets that name roles add up.
- The console and the API refuse to change those permissions (409). Floor's own `sys:` permissions,
  and making, renaming and removing roles, stay there. A new role has what the code says from the
  start.
- A permission the code gives an organization role is `feature:action`, each word in lower-case
  letters, digits, `-` and `_`. The deploy refuses another one. Organization roles can't have limits.
- The first release that names one chooses `code`, unless the project had set permissions by hand
  that differ: then it's `console`, and nothing changes until somebody chooses `code` in the
  settings. `GET …/auth/role-changes/from-code` says first what that would change. The first
  release that decides is recorded even when no role gets or loses anything, as a change without
  `roles`.
- The console shows it in **Auth › Roles and permissions** (the app's permissions read-only, who
  decides and how to change that, `console/src/pages/auth/role-source.tsx`) and on each deployment's
  page (`components/deploys/DeployRoles.tsx`). While the console decides, its review lists the
  routes and channels that ask for a permission somebody is about to lose, from what the live
  release said (`checks` in `GET …/auth/roles`).
- Code that stops naming them takes nothing away: the roles keep what they have, and the console
  sets it again.

`floor dev` doesn't change what organization roles may do; a deploy does. What each deploy shows is
in [deploys.md](deploys.md#who-may-do-what).

The last member who can manage members can't lose that role or leave (409); an operator can.
The project-wide `role` stays as it was, beside the organization roles.

**The active organization.** A session works in one organization at a time. A new sign-in
starts in the one the person used last, else their only one. The access token says which:

| Claim | Is |
|---|---|
| `org` | The active organization's slug (with organizations off: the person's `org`, as before) |
| `org_id`, `org_role` | Its id, and the person's role there |
| `org_permissions` | Everything that role allows there |
| `pending` | `"choose_org"`, when `required` is on and none is active |

`POST session/org` switches and answers a new access token (the refresh token stays). A role
change reaches a token at its next refresh; someone taken out of an organization loses it from
their sessions at once. A backend reads it all from `cx`: `cx.org()`, `cx.org_id()`,
`cx.org_role()`, `cx.org_permissions()`, and `cx.can(perm)` is true when the project role's
permissions or the active organization's role allow it.

**Invitations.** An invitation is to an email with a role, for `invite_days`. Its link
(`#type=org_invite&token=fai_…`, to one of the project's redirect URLs) proves the address:
`POST invitations/accept` signs the person in, making their account if they have none (whatever
the sign-up mode, with a password when a password method is the only way in). Signed in, a
person sees invitations to their confirmed email in `GET user/invitations`. The app never gets
an invitation's link; the console and the backend do.

**Domains.** An organization adds an email domain and proves it with a code sent to an address
at it (or an operator marks it verified). Any organization may claim a domain; one may have it
verified. With `auto_invite`, someone who signs in with a confirmed email there is invited, once,
and accepts in the app.

**Metadata.** Users, organizations and memberships carry `public_metadata` (the app reads it;
the backend and the console write it) and `private_metadata` (only the backend and the console).
Users also have `unsafe_metadata`, which they write themselves (`PATCH user`). Each is a JSON
object of at most 8 KB.

The app's organization calls (publishable key and access token; 403 while organizations are off):

| Call | Does |
|---|---|
| `GET user/orgs` | The person's organizations, with their role and permissions in each |
| `POST orgs` | Makes one; they get the creator role |
| `GET/PATCH/DELETE orgs/{org}` | One of theirs, by id or slug (`sys:profile:manage`, `sys:profile:delete`) |
| `GET orgs/{org}/members` | `sys:members:read` |
| `PATCH/DELETE orgs/{org}/members/{user}` | A role, or taking someone out (`sys:members:manage`); anyone may remove themselves |
| `GET/POST orgs/{org}/invitations`, `DELETE …/{id}` | `sys:members:manage` |
| `GET/POST orgs/{org}/domains`, `PATCH/DELETE …/{id}` | `sys:domains:read`, `sys:domains:manage` |
| `POST orgs/{org}/domains/{id}/verify` | `{ email }` sends a code to an address at the domain; `{ email, code }` verifies |
| `POST session/org` | `{ "org": "<id or slug>" }` (or `null`) → a new access token |
| `GET user/invitations`, `POST user/invitations/{id}/accept` | Invitations to the person's confirmed email |
| `POST invitations/accept` | An invitation link's token (and a password and name for someone new) → member, signed in |
| `GET roles` | The project's roles and what each allows |

`@usefloor/floor`'s `FloorAuth` has a method for each (`orgs()`, `createOrg()`,
`setActiveOrg()`, `activeOrg()`, `has({ permission })`, `invite()`, `acceptOrgInvitation()`, …).

## The console's API

Under `/v1/projects/{slug}/auth/…`, for operators:

| Call | Does |
|---|---|
| `GET/PUT settings` | The project's Auth settings |
| `GET users` | A page of users, searched with `q` and filtered by `status`, `role` (the project's own) and `org_role` (in some organization) |
| `POST users` | Makes a user: with a password, or invited by link (`send_invite`) |
| `GET/PATCH/DELETE users/{id}` | One user. Disabling them, or setting a password, ends their sessions |
| `POST users/{id}/sessions/end` | Ends that user's sessions |
| `POST users/{id}/reset` | Sends that user a reset link |
| `GET stats` | The Users page's numbers |
| `GET keys`, `POST keys/roll`, `PUT redirect-urls` | The publishable key and where people may be sent back |
| `GET events` | What happened, by user (kept 90 days) |
| `GET/POST orgs`, `GET org-stats` | Organizations (searched by name, slug or domain), making one with an `owner`, the page's numbers |
| `GET/PATCH/DELETE orgs/{org}` | One organization, its metadata and member limit |
| `GET/POST orgs/{org}/members`, `PATCH/DELETE …/{user}` | Members (with the other organizations each is in), adding a user, roles, metadata |
| `GET/POST orgs/{org}/invitations`, `DELETE …/{id}` | Invitations (`?all=true` for every status); the answer carries the link |
| `GET/POST orgs/{org}/domains`, `PATCH/DELETE …/{id}` | Domains, which an operator may mark verified |
| `GET/POST roles`, `PATCH/DELETE roles/{key}` | Roles and their permissions. The creator and default roles can't be deleted; a role people hold only with `?move_to={role}`, which they and open invitations then get |
| `GET/POST role-changes`, `POST role-changes/{id}/undo` | What changed in what roles may do; a POST saves several roles (`{ "roles": { "guard": ["gates:open"] } }`) as one change |
| `GET role-changes/from-code` | What each organization role would get and lose if the app's code decided |
| `POST permissions`, `DELETE permissions/{key}` | The project's `feature:action` permissions |
| `GET users/{id}/memberships` | A person's organizations |

## A product's backend

`cx.grant`, `cx.person`, `cx.disable_person` and `cx.enable_person` work on the project's own
users (`floor_auth::backend`). A grant to an address the project lacks makes the account and an
invite link to the project's first redirect URL, which the backend sends; Floor sends nothing.
Someone who signed up with the address and never confirmed it counts as new too, since anyone can
type somebody else's address: the grant answers with an invite link and leaves the account as it
is, and the role and `org` are theirs with the first proof of the address (that link, a sign-in
code, a confirm or a reset link). Taking a role away keeps the account and ends its sessions. With organizations on, a grant's
`org` makes the person a member of it with the default role (the organization is made if new).

## Moving over

Migration `20261119000002_auth_move.sql` made everyone who had a project role through Floor's
own sign-in a user of that project: email, name, organization (its slug), role, status and
password hash kept, and their Floor id kept in the first of their projects (by slug), so a
backend's stored `sub` still names them. Those projects got email and password turned on and their
hostnames as redirect URLs. Invited people who hadn't set a password need a new invite. Their
Floor accounts stay as they were.

Migration `20261211000001_auth_orgs.sql` turned each project's `users.org` slugs into
organizations (named by their slug) with those people as members (role `member`), gave the
project `admin` and `member` roles, and turned organizations on there, so the `org` claim keeps
naming the same slug for anyone in one. Nobody in a moved organization can manage it from the app
until an operator or the backend gives someone `admin`. `users.org` is kept but no longer read
while organizations are on.

## At the project's own address

With `[deploys] projects_domain` set, Floor answers `/auth/v1/<project>/…` and the project's
[live updates](realtime.md) at the project's address (`https://oak.floor-apps.example`), whatever
is deployed there, or nothing ([gateway.md](gateway.md#project-addresses)). `GET
/v1/projects/{slug}/auth/keys` and Auth › Keys and URLs give that address once the project has it.
Another project's paths there are a 404.

- **It starts when the project is set up for sign-in:** when it has a user, or someone in its team
  has opened Auth › Keys and URLs. A call from an app never sets a project up.
- **Floor's own address goes on answering,** so apps that have it built in need no change, and
  nobody is signed out.
- **Tokens name Floor as their issuer** (`server.public_url`) whichever address they came from.

On the customer's own hostnames (`oak.example.com`) and previews, a deployed site passes the same
paths on, so its app signs in on its own origin. An app deployed there that covers the path gets
it instead.

## Not yet

- Google, Microsoft, Apple and other OpenID Connect providers.
- Taking away the old product sign-in through Floor's OpenID Connect pages, once products have moved.
- `@usefloor/floor-ui`, a drop-in sign-in form, comes later. Each product draws its own pages.
- For organizations: membership requests, role sets per organization, per-organization SAML or
  OpenID Connect, and backend calls on the link (`cx.orgs…`; the backend reads the active
  organization from `cx` and manages organizations through the console's API meanwhile).
