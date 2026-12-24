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
| `function_cpu_ms` | Not billed yet: processor time of the instances of functions. |
| `function_memory_mb_s` | Not billed: the memory those instances used, times how long. |
| `function_starts` | Not billed: how often an instance was started. |

Usage is kept with the team that used it (`billing.usage.org_id`): a deleted project's stays on the
bill, and a new project with the same slug starts at nothing.

Counters are kept in memory (`floor_core::meter`) and added to `billing.usage` every minute. If
that write fails, the counts are kept for the next try. Levels are recorded every 15 minutes.

`function_cpu_ms` (Function CPU) is measured for projects whose code runs as functions, and on
the bill, but not billed: a priced line costs nothing until its meter is in `COUNTED`
(`prices.rs`), and the console says "Not counted yet" (YAR-174). It is CPU time, as Cloudflare
Workers and Vercel's Active CPU bill: time spent waiting on the database or a fetch is free. It's
read from outside the instance ([functions.md](functions.md#what-it-uses)), so gVisor and the
instance's start are in it. Backends that link to Floor run on their own, so theirs isn't known.

Before it's billed: usage from earlier in a team's running period would be on that period's bill
too, so start with a new period or leave the days before out.

## The spend limit

A Paid team's spend limit covers usage past the allowances; the base doesn't count toward it.
An hourly check:

1. Emails the owners at each share in `notify_at` (50%, 80%, 100%), once each per period.
2. At 100%, records when the limit was reached. The team has `grace_days` (7) of grace.
3. After the grace, the team's state is `slowed`.

A limit above the usage so far (or none) clears the reached time, and the shares not reached yet
send their emails again. Saving the same limit changes nothing. The period's usage charge is capped
at the limit, and so is the bill the team sees.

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
up, the team pays or moves to Paid. The caps on devices, files and database size count what there is
now, so using less lifts them too. Because usage is written every minute and gates set every 5,
a team can go a few minutes past a cap before it stops.

## Paddle

Floor uses Paddle Billing. Card details only go into Paddle's own checkout frame or update page;
Floor gets the card's brand, last four digits and expiry from Paddle's webhook.

### Set it up

Do this in a sandbox account first (sandbox-vendors.paddle.com), then again in the live one. The
live account also has to pass Paddle's checks of the business before it can take money.

1. In Paddle, Developer tools > Authentication, make an API key with these permissions: read and
   write for products, prices, client-side tokens, notification settings, transactions,
   subscriptions and checkout settings.
2. On the server, let floord make the rest and write the settings:

   ```bash
   read -rsp 'Paddle API key: ' PADDLE_API_KEY && export PADDLE_API_KEY
   sudo --preserve-env=PADDLE_API_KEY systemd-run --quiet --pipe --wait --collect \
     -p EnvironmentFile=/etc/floor/floord.env -E PADDLE_API_KEY \
     /usr/local/bin/floord --config /etc/floor/floord.toml paddle-setup --env-file /etc/floor/floord.env
   ```

   (`read` keeps the key out of the shell's history.)

   It makes the "Floor Paid" product with its monthly price (`paid.base` in the prices file), the
   "Floor usage" product, the console's client token, and the webhook to
   `<public_url>/v1/billing/paddle`. It also gives Paddle's form the console's look
   (`style` in `setup.rs`; change it there, not in Paddle), unless the account sells other
   products too, as the look is the whole account's. What's there already is used again, so it can run any time.
   Without `--env-file` it prints the settings instead.
3. In Paddle, Checkout > Checkout settings, set the default payment link to
   `<public_url>/billing`. Paddle makes no transactions without one, and it's where the links in
   its emails go. If the account already has one, for another product, leave it: Floor's checkout
   opens on its own page and doesn't use it, but that product's links do. Paddle's emails to Floor's
   customers then link to that product, so a live account of its own is better for Floor. For the
   live account, first add the domain under Website approval.
4. `[server] hosted = true` in floord.toml, if it isn't yet, and restart floord.

The settings, as floord.toml has them (floord.env: `FLOORD_BILLING__PADDLE__API_KEY` and so on):

```toml
[billing.paddle]
environment = "sandbox"          # or "production"
api_key = "pdl_sdbx_apikey_..."
client_token = "test_..."        # Paddle.js, safe in the browser
webhook_secret = "pdl_ntfset_..."
base_price_id = "pri_..."        # the $5 a month price
usage_product_id = "pro_..."     # the product usage charges are billed under
```

floord doesn't start with a sandbox key in production, or the other way round.

### How it works

- **Go Paid**: `POST /v1/team/billing/checkout` makes a Paddle transaction for `base_price_id`,
  and the Billing page opens it in Paddle's inline checkout. The team gets the same transaction
  until it's paid, so two tabs can't pay twice. Its `custom_data` has the team's id, signed by
  Floor: Paddle.js can open a checkout with any custom data, so an id alone isn't believed.
  Paddle's `subscription.created` webhook makes the team Paid. If a team with a live subscription
  gets a second one all the same, Floor cancels the second and logs an error; refund its payment
  in Paddle.
- **Usage**: from three hours before a period ends, until Paddle locks the subscription 30
  minutes before it renews, the `billing.charges` job (every 10 minutes) adds the period's usage,
  up to the limit, to the subscription. It's a one-off charge billed with the renewal.
  `billing.charges` keeps it to once a period; after a try whose answer never came, Floor asks
  Paddle whether the charge is there before trying again. One team's failure doesn't stop the
  others, and shows in the job's note.
- **A team leaving Paid** is charged at once instead, because Paddle forgives what waits for a
  renewal when a subscription ends. Paddle takes no payment under $0.70, so less than that isn't
  charged, and a declined card isn't asked again. Once it's charged, the team can't take leaving
  back: usage already waiting for the renewal would come back too, and be paid twice.
- **Card**: a subscription has one card. "Change card" asks Paddle for an
  update-payment-method transaction and opens it in Paddle.js; the new card replaces the old one.
  Paddle doesn't let go of a card an active subscription uses, so "Remove card" is Move to Free,
  said as such.
- **Move to Free**: schedules the subscription to cancel at the period's end; "Stay on Paid"
  removes the scheduled change.
- **Webhook**: `POST /v1/billing/paddle`. It checks `Paddle-Signature` (HMAC-SHA256 of
  `ts:body`, within 5 minutes). Each event is recorded in `billing.paddle_events` in the same
  database transaction that applies it, so it counts once, and one that failed is applied when
  Paddle sends it again. Events come out of order: one older than the newest applied is left out.
  Subscription events update `billing.accounts`; transaction events update `billing.receipts`.

### Give a team Paid

A team can be on Paid without paying: no card, no bill, no limit, and nothing held back. On the
server, with the team's slug:

```bash
sudo -u postgres psql floor -c "INSERT INTO billing.accounts (org_id, plan, paid_since, spend_limit_cents) SELECT id, 'paid', now(), NULL FROM identity.orgs WHERE slug = 'TEAM' ON CONFLICT (org_id) DO UPDATE SET plan = 'paid', paid_since = now(), spend_limit_cents = NULL, limit_reached_at = NULL, past_due_since = NULL, updated_at = now()"
```

Only for a team that has no Paddle subscription. Set `plan` back to `'free'` to end it; the team
can then go Paid itself.

The team can also start paying without that: "Add a card" on its Billing page is the checkout a Free
team gets. Paddle keeps a card only with a subscription, so there's no card on file without a bill.
Once it's paid, the team is billed like any other: the base from that day, usage from that day on,
and the usual spend limit, set as the checkout is made. If it leaves Paid later, it goes to Free, not
back to Paid for nothing.

## API

| Route | Who |
| --- | --- |
| `GET /v1/team/usage` | Anyone in the team |
| `GET /v1/team/billing` | Owners (hosted) |
| `PUT /v1/team/billing/spend-limit` `{ "limit_cents": 5000 }` or `null` | Owners |
| `POST /v1/team/billing/checkout` | Owners of a team without a subscription (Free, or given Paid): the transaction to start paying with |
| `POST /v1/team/billing/card` | Owners |
| `GET /v1/team/billing/receipts/{id}` | Owners: a link to the PDF |
| `POST /v1/team/billing/move-to-free`, `/keep-paid` | Owners |
| `GET /v1/admin/billing`, `/v1/admin/teams/{slug}/billing` | Super admins |
| `POST /v1/billing/paddle` | Paddle (signed) |
