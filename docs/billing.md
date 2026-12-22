# Billing

Billing is part of Floor's hosted service (`[server] hosted = true`). A self-hosted Floor still
counts usage, and its teams can see the Usage page, but it has no Billing page and takes no
payments.

## Plans and prices

All prices live in one file: `crates/floord/src/billing/prices.toml`. floord builds it in. To
change a price without a new build, copy the file, edit it, and point floord at the copy:

```toml
[billing]
prices = "/etc/floor/prices.toml"
```

Then restart floord. The file holds:

- `[free]`: how many projects a Free team may have, and its monthly caps.
- `[paid]`: the base each Paid team pays a month, the spend limit a team starts with, the days
  of grace at the limit, the days a failed payment is retried, and the shares of the limit at
  which owners get an email.
- `[[paid.lines]]`: one line per thing on the bill. Each has what is included, the price, and
  how much of it that price buys (`per`). A `level` line bills the period's highest day (devices,
  database, files) instead of adding the days up.

The current numbers are a proposal, not final.

## What is counted

| Meter | How |
| --- | --- |
| `function_calls` | Each call the engine runs that ends ok or with an error. |
| `device_messages` | Each MQTT message into Floor, by the project in the device's username. |
| `realtime_messages` | Each realtime publish. |
| `data_out_bytes` | The gateway's traffic out for the day, recorded every 15 minutes. |
| `active_devices` | Devices seen that day (level). |
| `database_bytes` | The project's database size (level). |
| `file_bytes` | Files and recordings kept (level). |

| `function_wall_ms` | Not billed: how long handlers took, from a trigger reaching the backend to its ack. |

Counters are kept in memory (`floor_core::meter`) and added to `billing.usage` every minute. If
that write fails, the counts are kept for the next try. Levels are recorded every 15 minutes.

`function_cpu_ms` (Function CPU) is on the bill but not counted yet, so it costs nothing. It is
CPU time, as Cloudflare Workers and Vercel's Active CPU bill: time spent waiting on the
database or a fetch is free. Today's backends are native processes, where one trigger's CPU
can't be told apart, so it waits for functions to run in the shared workerd pool, which can
time each request's CPU. Wall time is kept as `function_wall_ms` to see what calls cost Floor
meanwhile.

## The spend limit

A Paid team's spend limit covers usage past the allowances; the base doesn't count toward it.
An hourly check:

1. Emails the owners at each share in `notify_at` (50%, 80%, 100%), once each per period.
2. At 100%, records when the limit was reached. The team has `grace_days` (7) of grace.
3. After the grace, the team's state is `slowed`.

Raising the limit (or removing it) clears the reached time and starts the emails over. The
period's usage charge is capped at the limit.

## What billing holds back

Every 5 minutes (hosted only), the `billing.gates` job works out each team's standing and sets
a gate on each of its projects (`floor_core::meter::set_gates`). Floor's own team is never held
back.

**Slowed** (a Paid team past its grace): function calls, device messages and realtime messages
run at most 10 a second per project (`SLOWED_PER_SECOND`). Function triggers over that wait in
the project's queue and go in order, a few a second; its jobs stay in their queues until their
turn, so none loses an attempt. Device and realtime messages over it are dropped.

**Stopped** (a Free team at a cap, or a Paid team whose payment failed for longer than
`past_due_days`), for each cap reached:

| Cap | What stops |
| --- | --- |
| Function calls | Triggers aren't run (queue jobs go back to their queue). |
| Device messages | Messages from devices are dropped (QoS 1 is still acknowledged). |
| Active devices | New devices can't claim; devices already in the project still can. |
| Files | New uploads are refused. |
| Database | The project's app role reads only (`default_transaction_read_only`); its open sessions end so apps reconnect under it. Lifted the same way. |
| Projects | A Free team can't make more than `free.projects` projects. |

Nothing is deleted. A gate lifts at the next run after the period starts over, the limit goes
up, the team pays or moves to Paid. Because usage is written every minute and gates set every 5,
a team can go a few minutes past a cap before it stops.

## Paddle

Floor uses Paddle Billing. Card details only go into Paddle's own checkout frame or update page;
Floor gets the card's brand, last four digits and expiry from Paddle's webhook.

```toml
[billing.paddle]
environment = "sandbox"          # or "production"
api_key = "pdl_sdbx_apikey_..."
client_token = "test_..."        # Paddle.js, safe in the browser
webhook_secret = "pdl_ntfset_..."
base_price_id = "pri_..."         # the $5 a month price
usage_product_id = "pro_..."     # the product usage charges are billed under
```

- **Go Paid**: the Billing page opens Paddle's inline checkout for `base_price_id`, with the
  team's id in `custom_data.org_id`. Paddle's `subscription.created` webhook makes the team Paid.
- **Usage**: in the last two hours of a period, floord adds the period's usage (up to the limit)
  to the subscription as a one-off charge billed with the next renewal. `billing.charges` keeps
  this to once per period.
- **Card**: "Change card" asks Paddle for an update-payment-method transaction and opens it in
  Paddle.js.
- **Move to Free**: schedules the subscription to cancel at the period's end; "Stay on Paid"
  removes the scheduled change.
- **Webhook**: `POST /v1/billing/paddle`. It checks `Paddle-Signature` (HMAC-SHA256 of
  `ts:body`, within 5 minutes) and keeps each event id once in `billing.paddle_events`.
  Subscription events update `billing.accounts`; transaction events update `billing.receipts`.
  If handling fails, the event is forgotten so Paddle's retry is handled again.

In Paddle's dashboard, add a notification destination for that URL with the subscription and
transaction events, and allow the console's domain for checkout.

## API

| Route | Who |
| --- | --- |
| `GET /v1/team/usage` | Anyone in the team |
| `GET /v1/team/billing` | Owners (hosted) |
| `PUT /v1/team/billing/spend-limit` `{ "limit_cents": 5000 }` or `null` | Owners |
| `POST /v1/team/billing/card` | Owners |
| `GET /v1/team/billing/receipts/{id}` | Owners: a link to the PDF |
| `POST /v1/team/billing/move-to-free`, `/keep-paid` | Owners |
| `GET /v1/admin/billing`, `/v1/admin/teams/{slug}/billing` | Super admins |
| `POST /v1/billing/paddle` | Paddle (signed) |
