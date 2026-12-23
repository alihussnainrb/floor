# Webhooks

Floor tells a product's backend what happened by posting signed JSON to URLs the project
registers: devices, rules, alerts and messages.

## Events

| Type | When | `data` |
|---|---|---|
| `device.online` | A device connected to MQTT | `device` (hardware ID), `device_id`, `at` (unix seconds), `reason` |
| `device.offline` | A device disconnected or its keepalive ran out (also found by the minute-by-minute reconcile) | same |
| `device.command` | A command was acked, failed or timed out | `command`: id, device, name, args, status, result, error, timestamps |
| `release.paused` | A rollout paused itself: too many devices failed, or its file changed | `release`, `target`, `kind`, `version`, `installed`, `failed`, `total`, `reason` |
| `release.completed` | A rollout reached its last device | same, `reason` null |
| `rule.fired`, `rule.cleared` | One of the project's rules started or stopped holding (a rule's webhook step can name its own event instead) | `rule`, `device`, `value`, `title`, `since` (unix seconds), `severity` |
| `alert.fired`, `alert.resolved` | An alert opened or closed | `id`, `rule`, `severity`, `summary`, `labels`, `value` |
| `message.received` | A reply came in on WhatsApp | see [messaging.md](messaging.md) |
| `message.status` | An email, SMS, WhatsApp or push was sent, delivered, read or failed | see [messaging.md](messaging.md) |
| `webhook.test` | Sent from the console or `floor webhooks test`, to that endpoint only | `message`, `sent_by` |

An endpoint's filter lists event types or prefixes (`device.*`); an empty filter, or `*`, takes
every event, including types Floor adds later.

## Request

```http
POST https://lights.example.com/api/floor/events
Content-Type: application/json
User-Agent: Floor-Webhooks/1
Floor-Event: device.offline
Floor-Delivery: 01a1cf49-dcff-7794-9728-4cf2a3af1fd0
Floor-Signature: t=1794479087,v1=5b0e…

{"id": "<event id>", "type": "device.offline", "project": "sl",
 "created_at": "2026-11-12T10:24:46.739Z", "data": {"device": "SL-GW-0142", …}}
```

- **Delivered** means a 2xx answer within 10 seconds. Redirects aren't followed.
- **Retries** follow 30 s, 2 min, 10 min, 30 min, 2 h, 6 h and 15 h: 8 attempts over about 24
  hours. Then the delivery is **failed** and stays in the log until someone redelivers it.
  Redelivery starts a fresh set of 8 attempts.
- Retries carry the same `Floor-Delivery` ID, so a receiver can drop duplicates. The event `id`
  is shared by every endpoint that received the event.
- Order isn't guaranteed: use `created_at` (and `data.at`) rather than arrival order.

## Verifying the signature

Each endpoint has its own secret (`whsec_…`), shown once when the endpoint is added or the
secret rotated. Floor keeps it sealed with the master key; the console shows only its last 4
characters.

`v1` is the hex HMAC-SHA256 of `"<t>.<raw body>"` with the secret. Check it against the raw
bytes before parsing, compare in constant time, and reject a `t` more than 5 minutes off.

```ts
import { createHmac, timingSafeEqual } from 'node:crypto'

export function verifyFloor(secret: string, header: string, rawBody: string) {
  const parts = Object.fromEntries(header.split(',').map((p) => p.split('=', 2)))
  const t = Number(parts.t)
  if (!t || Math.abs(Date.now() / 1000 - t) > 300) return false
  const expected = createHmac('sha256', secret).update(`${t}.${rawBody}`).digest()
  const given = Buffer.from(parts.v1 ?? '', 'hex')
  return given.length === expected.length && timingSafeEqual(given, expected)
}
```

`floor webhooks receive` runs a local endpoint that does exactly this and prints each event,
which is the quickest way to watch events while building a receiver:

```bash
floor webhooks add sl http://127.0.0.1:4000/floor --event 'device.*' --description "My laptop"
FLOOR_WEBHOOK_SECRET=whsec_… floor webhooks receive --listen 127.0.0.1:4000
floor webhooks receive --listen 127.0.0.1:4001 --status 502   # answer 502 to watch retries
```

Endpoints must be on the public internet. Floor refuses private addresses: loopback, LAN,
link-local (cloud metadata), CGNAT and unique-local IPv6.
- **When it checks.** Both when an endpoint is added, and on every delivery.
- **Names are checked too.** A name is resolved once, and the request goes to exactly the
  address that was checked.
- **Development.** The local endpoint above works because `deploy/floord.dev.toml` sets
  `[webhooks] allow_private_endpoints = true`. Never set it in production: any project's token
  could then point Floor at its own network.

Deliveries run in parallel, 64 at a time across all projects and at most 16 per project and 4 per endpoint, so an
endpoint that never answers slows only its own deliveries.

## Managing endpoints

Console: **Webhooks → Endpoints** (add, filter events, rotate the secret, send a test, disable,
edit, delete) and **Delivery log** (filter by status, request and response of each delivery,
redeliver one or every failed delivery).

CLI:

```bash
floor webhooks list [sl]
floor webhooks add sl <url> [--event device.offline …] [--description …]
floor webhooks update sl <id> [--url …] [--event …] [--enabled false]
floor webhooks rotate-secret sl <id>
floor webhooks test sl <id>
floor webhooks deliveries [sl] [--status failed]
floor webhooks delivery sl <delivery id>
floor webhooks redeliver sl <delivery id>
floor webhooks redeliver-failed [--project sl]
floor webhooks remove sl <id>
```

HTTP, for an operator or the project's own backend (service token):

| Method and path | |
|---|---|
| `GET/POST /v1/projects/{slug}/webhooks` | list, add (returns the secret once) |
| `GET/PATCH/DELETE /v1/projects/{slug}/webhooks/{id}` | read, change (`url`, `description`, `events`, `enabled`), delete |
| `POST /v1/projects/{slug}/webhooks/{id}/secret` | rotate; the old secret stops working at once |
| `POST /v1/projects/{slug}/webhooks/{id}/test` | queue a `webhook.test` |
| `GET /v1/projects/{slug}/webhook-deliveries?status=&endpoint=&before=&limit=` | the log, newest first; `before` is the last delivery of the page before |
| `GET /v1/projects/{slug}/webhook-deliveries/{id}` | one delivery with its body and last response |
| `POST /v1/projects/{slug}/webhook-deliveries/{id}/redeliver` | queue again |
| `POST /v1/projects/{slug}/webhook-deliveries/redeliver-failed` | queue every failed delivery again |
| `GET /v1/admin/webhooks`, `GET /v1/admin/webhooks/deliveries`, `POST /v1/admin/webhooks/deliveries/redeliver-failed` | operators, across projects |

## Inside floord

- Every emitted event also goes to in-process listeners (`WebhooksState::listen`, a broadcast
  channel that drops for a listener that falls behind): the engine hands them to backends with
  an `#[event]` trigger, whether or not the project has endpoints.
- Events and deliveries live in the `webhooks` schema. Emitting an event stores it with one
  delivery per enabled, matching endpoint, in one transaction, and wakes the worker.
- The worker claims up to 32 due deliveries at a time (`FOR UPDATE SKIP LOCKED`) and attempts
  them concurrently, so several floord processes can share the queue. A delivery left mid-attempt
  by a stopped floord is retried after 2 minutes.
- Events are removed after 7 days unless a delivery is still queued; an event with a failed
  delivery stays for 30 days after it failed, so it can be redelivered (`webhooks.retention`,
  hourly, in the platform task log).
