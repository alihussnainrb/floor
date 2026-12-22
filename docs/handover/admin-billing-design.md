# Handover: admin panel, billing and design (2026-12-22)

This covers the work on branch `claude/project-thread-pgwq8p` (PR #18). The framework v2 and
device SDK work have their own handovers.

## Where things stand

| Area | State | Where |
| --- | --- | --- |
| Round 10 console redesign (Home, Devices, Deploys, SQL editor, every page, AI tools, Connect) | Merged (PR #15, #16) | `console/src/pages/**` |
| Admin panel pages (Overview, Resources, Usage, Early access, People, Teams…) | Merged (PR #17) | `console/src/pages/admin/`, `crates/floord/src/admin.rs` |
| Customer Usage + Billing, Paddle **test mode** | Merged (PR #17) | `docs/billing.md`, `crates/floord/src/billing/` |
| Billing holds: spend limit gates, slowed/stopped teams, Free caps | In PR #18 (open, checks green) | `floor_core::meter`, `billing.gates` job |
| Super users (YAR-104, YAR-105) incl. the cutover | In PR #18 | `docs/accounts.md` "Super users", `crates/identity/src/superusers.rs` |

PR #18 needs Ali's review and merge. Nothing in it is deployed.

## Super users (admin panel accounts)

- These accounts are separate from customers: `identity.superusers` plus their own sessions,
  passkeys, tokens and links (migration 20261219000001). Today's operators were copied into it
  with the same id.
- To sign in you enter a password and then an authenticator (TOTP) code. A passkey on its own
  also works. Sessions last 12 h at most and end after 30 min idle.
- Token prefixes: `fsu_` sessions, `fsa_` tokens, `fsk_` links. `fss_` was already taken by
  the SSO cookie.
- Cutover (20261219000003): old operator `fls_`/`flp_` sessions and tokens are ended and refused.
  `users.operator` grants nothing, and the API answers 422 if anyone tries to set it.
- A password alone never adds a second factor to an account that has one. An authenticator app
  being set up waits in `totp_pending_*` until a code from it checks out (20261219000004).
- Locked out: another super user resets their sign-in on the Super users page, or
  `sudo floor-superuser <email> [--forget-authenticator]` on the server prints a link.
- Console accounts come from `team_role` (`floor users create --team-role owner --org …`), not
  `--operator`.
- Console pages: `/admin/login`, `/admin/welcome#fsk_…`, `/admin/super-users`.
- Seeding in tests:
  - A customer: `POST /users`, then `UPDATE identity.users SET customer = true`.
  - A signed-in super user: insert into `identity.superusers` and `superuser_sessions`, with
    `token_hash = floor_identity::tokens::hash(token)` and `mfa_at = now()`.

## Next, in order (Linear project Floor, milestone "Admin panel on its own")

1. **YAR-107**: serve the `/v1/admin` API only on the admin host.
2. **YAR-108**: put the console at the root of the admin host, with redirects.
3. **YAR-100**: the sign-in redirect.
4. **YAR-109 / YAR-102**: Overview, Teams and Usage totals; Gateway becomes Domains.
5. **YAR-111 → 112 / 113**: support access, which unblocks **YAR-110** (super users stop
   reaching every project).
6. **YAR-106**: done in PR #18, except running `floor` commands against the admin host.
7. Super users can't add passkeys or GitHub sign-in yet.

Billing was on hold (Ali, 2026-12-19) and started again on 2026-12-22. What's left is in YAR-173 to
YAR-175, under YAR-169:
- done in the Paddle sandbox on 2026-12-22: setup, checkout (paid and declined), webhooks (Paddle's
  events, delivered by hand), card change (opened), receipts, moving to Free and back, usage charges
  with the renewal and at once. Not done: a renewal, a failed renewal, and webhooks from Paddle to a
  deployed floord;
- Floor gets a Paddle account of its own (Ali, 2026-12-22), sandbox and live. That first run used
  Yarrel Work's sandbox account, whose checkout names Yarrel as the seller. In the new one, run
  `floord paddle-setup` and set the default payment link (`docs/billing.md`);
- billing CPU time once functions run in workerd (`function_cpu_ms` is not billed yet; wall time
  is kept as `function_wall_ms`);
- from the review of PR #18 (YAR-175): the database hold (finding 2: an app can turn it off, and it
  blocks deletes) and the smaller gaps. The other six findings are fixed.

## Deploying PR #18

Merging deploys production, and `deploy/server` changed, so the whole install runs. Then:
1. Every operator session, CLI sign-in and access token stops working. Sign in again: the app
   with the usual account (an owner of Floor's team), and the admin panel at `/admin/login`
   with the same email and password, which then sets up an authenticator app.
2. An operator with a passkey finishes the admin sign-in with it. One without a password runs
   `sudo floor-superuser <email>` on the server for a link.
3. Scripts and MCP clients that used an operator's `flp_` token need a new one.

## Design

- Generators for every round of design boards are in `design/`. See `design/README-r10.md`,
  with `gen_r10.py`, `r10/r10.css`, `ds/` and `brands.json`.
- Canvas pages:
  - r10 Production
  - r10b Every page
  - r10c AI tools
  - r10d Admin panel
  - r10e Billing and payments
- The design system artifact is "Floor" (https://claude.ai/artifact/JRMpCKq5gy9KiTfNsA9hvE).
- Screenshots are too big for git (about 64 MB). They're in the project files under
  `screens/r10/` (designs) and `screens/r10-built/` (built pages).
- Rules Ali set:
  - Every page is a sidebar plus one page pane. No three-column list-and-detail split. A right
    rail inside the page is fine, and so is the 360 px Ask Floor column.
  - Sample data must match the real product: project Street Lights (`sl`),
    `lights.yarrel.com`, and the targets api, dashboard and alerts.
  - The team plan chip says "Paid".
- Contrast misses to fix in the tokens (both dark theme): faint text on popovers is 4.41:1,
  and white on the solid destructive colour is 4.47:1.

## Learnings

- CI runs `cargo clippy --all-targets -D warnings`. Run the same command locally rather than
  filtering its output: `type_complexity` hit twice.
- `cargo check --workspace --tests` fails in the cloud container because ort-sys can't download.
  Check crate by crate instead.
- Console button variants are primary, secondary, ghost, danger and danger-outline. There is no
  "destructive".
- Seeing billing or feedback pages locally needs `server.hosted = true`.
- In the realtime Connect test, wait for the device's SubAck before ringing, or the ring can be
  lost.
- Other threads merge PRs without moving their Linear issues. When asked to sync, check merged
  PRs against Linear.
