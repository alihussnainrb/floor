# Accounts: super admins, customers and early access

Floor's console has two kinds of people:

- **Super users** (`identity.superusers`, see [Super users](#super-users-the-admin-panels-own-accounts)):
  the people who run this Floor, with accounts of their own and a second factor. They sign in to
  the admin panel, not the console, and see everything: the server, every project, every team, and **Accounts** (People, Teams,
  and Early access on Floor's hosted service). Like PocketBase's superusers or InsForge's root admin.
- **Customers** (`users.customer`): people from a team (an organization). They see only their
  team's projects (`core.projects.org_id`), and only the project pages that use the project's
  own API (`/v1/projects/{slug}/…`). Their role in the team is `users.team_role`: `owner` or
  `developer`.

## What a customer's session reaches

floord answers a customer's request (`Principal::Member`) only when it names one of their
team's projects: `/v1/projects/{slug}/…` for a project of their team, or a few routes of their
own (`/auth/me`, `/projects`, `/team`, passkeys). Another team's project answers 404, like one
that doesn't exist. Everything Floor-wide (every project's devices, messages and alerts, the
server, backups, metrics) is the admin API, `/v1/admin/…`, which answers them 403.

So each Floor-wide list the console shows on a project's page has a per-project route that
returns the same rows for that project only, and the console calls that one inside a project
(for super admins too):

| Floor-wide, under `/v1/admin` (super users) | One project's, under `/v1` |
| --- | --- |
| `/devices`, `/devices/{id}/…` | `/projects/{slug}/devices`, `/projects/{slug}/devices/{id}/…` (404 for a device of another project) |
| `/messages`, `/messages/stats`, `/messages/{id}` | `/projects/{slug}/messages`, `…/messages/stats`, `…/messages/{id}` |
| `/logs`, `/logs/hits` | `/projects/{slug}/logs`, `…/logs/hits` (the project filter always applies) |
| `/alerts` | `/projects/{slug}/alerts`: its alerts and Floor's rules, without Floor's on-call contacts |
| `/deployments`, `/repos`, `/releases`, `/templates`, `/webhooks`, `/media/cameras` | `/projects/{slug}/…` of the same name |

A customer may link a repository to a project only if their team has it linked already (a new
environment's branch): Floor's GitHub App reads every repository it was given, so super admins link a
team's first one.

## Early access

Early access is for Floor's own hosted service only, which sets `hosted = true` under `[server]`.
A self-hosted Floor has no landing page and no strangers asking in: its routes aren't there
(`/v1/early-access…` answers 404), the console has no Early access tab, and its people are the ones
its super admins add under **People** and **Teams**. This follows how platforms that are both
hosted and self-hosted split them: Supabase's `IS_PLATFORM`, Sentry's single-organization default,
Plausible's invite-only registration.

On the hosted service, new accounts are set in **Accounts › Early access › New accounts** (`identity.signup_settings`):

| Mode | What the landing page's form does |
| --- | --- |
| `early_access` (default) | Saves a request; a super admin approves or declines it. |
| `closed` | Says Floor isn't taking new teams. Nothing is saved. |
| `open` | Approves the request straight away. |

The form posts to `POST /v1/early-access` (any origin may send it and `GET
/v1/early-access/status`, so the landing page can live elsewhere, such as Vercel). Asking again
with the same email updates a waiting request; an email that has an account already gets the
same answer and changes nothing. A hidden `website` field catches bots, and asking is rate
limited by address and by email.

**Approving** makes the account (a customer, `invited`) and a one-time link to
`/onboard#token=…`, valid for 7 days. Floor emails it from its own email sender; when it has
none, the console shows the link for the super admin to send themselves. **Send a new link** makes a
fresh one for someone who hasn't used theirs (the old one stops working).

**Onboarding** (`/onboard`): the link signs them in, then they

1. pick how to sign in next time: a passkey here, GitHub (matched by a verified email) or a
   link by email, whichever this Floor offers;
2. name their team (`POST /v1/team`, which makes the organization and makes them its owner);
3. make a first project, or skip.

## Teams

**Accounts › Teams** lists every team: its people, the projects it owns, and where it came from
(who approved it). **Suspend** locks a team's people out of the console (every request answers
403, their own account included) until it's reactivated; its projects keep running. Floor's
own team (`floor`) can't be suspended, and a team can be deleted only when it has no people and
no projects.

## What customers can't do yet

- Open a project's Email domains (Floor's relay).
- Link a repository their team hasn't linked yet.

Floor's own team (`floor`) can do both, for its projects: the GitHub App and the relay are its
own (`Reach::FloorTeam` in `floor_identity::auth`).

A project's Sign-in and access page shows a customer their team (owners invite on the Team page),
the project's roles, and the apps people open with their Floor account (web and native sign-in
clients). Service clients are its server keys, under Auth, Keys and URLs.

## Super users (the admin panel's own accounts)

Super users are accounts of their own (`identity.superusers`, migration `20261219000001`), apart
from customers' (`identity.users`). Operators of before were copied in with the same id, password,
passkeys and GitHub link; their own account stays, as an owner in Floor's team (`floor`).

- **Signing in** (`/admin/login`, `floor_identity::superusers`): a password, then a 6-digit code
  from an authenticator app (TOTP, RFC 6238), set up at the first sign-in; or a passkey, which
  counts as both. 5 tries per email and per code in 15 minutes; each code works once. An account
  with a passkey and no authenticator app finishes with the passkey: a password alone never adds
  a second factor to an account that has one. A new authenticator app takes over from the old
  one when a code from it checks out, not before.
- **Sessions** are `fsu_…`: 12 hours at most, 30 minutes idle. Until the code is checked a
  session can only finish signing in (10 minutes).
- **Tokens** are `fsa_…` (`POST /v1/admin/tokens`), for the CLI and scripts: they always expire,
  in 90 days at most.
- **Invites and resets** are `fsk_…` links to `/admin/welcome#…`: 24 hours, once. Super users
  are listed, added and turned off at `/admin/super-users` (`/v1/admin/superusers`). The admin
  token adds only the first one. Adding, turning off and resetting need a code from the last
  15 minutes. The audit log names them `superuser:<email>`.
- **Lost phone or passkey.** Another super user resets their sign-in on that page, with *They lost
  their phone or passkey too* (`POST /v1/admin/superusers/{id}/reset`,
  `{"forget_authenticator": true}`). When nobody can, the server can: `sudo floor-superuser
  <email> --forget-authenticator` prints a link (`floord superuser`; [server.md](server.md)).
  The same command with `--name` adds the first super user.

- **The admin API** is `/v1/admin/…`: accounts, teams, early access, domains, logs, metrics,
  alerts, backups, packages, settings, and every project's devices, deployments, queues and so on
  in one list. Only super users and the admin token may call it (`require_superuser`). When the
  admin panel has its own address (`server.admin_url`), the API answers there and is 404
  anywhere else, and `fsu_`/`fsa_` tokens work there and are refused anywhere else
  (`crates/floord/src/hosts.rs`). Before December 2026 these routes were at `/v1/…`; for one
  release the old paths answer 410 with the new one. `/v1/gateway/…` is now `/v1/admin/domains/…`.

The cutover (migration 20261219000003) ended every console session and access token of an old
operator account. `users.operator` now grants nothing, and the API refuses to set it: such an
account is a customer in Floor's own team, and its person signs in to the admin panel as a super
user (the migration before copied them, same id).

**Who uses the console.** `team_role` (`owner` or `developer`, with `org`) on
`POST /v1/admin/users`, `POST /v1/admin/invites` and `PATCH /v1/admin/users/{id}` makes an
account a customer in that team; `null`
takes the console away and signs them out. On the CLI: `floor users create --org acme --team-role
owner` (and `invite`). Without it an account only signs in to products.

Still to do: adding passkeys and GitHub sign-in for super users; super user sign-in only on the
admin host (YAR-107).
