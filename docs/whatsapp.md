# Messaging: WhatsApp

Products send WhatsApp messages with the same messages API as email and SMS. Each WhatsApp
number is one of the project's **providers** (kind `openwa`, channel `whatsapp`): Floor picks
the number, paces sends, warms new numbers up and fails over to the backup, and passes replies,
delivery receipts and the files people send back to the project. The phones are linked through
**OpenWA** (rmyndharis/OpenWA, MIT), a service on the Baileys engine that floord drives over
REST and that posts signed events back to floord. The code is `crates/notify/src/whatsapp.rs`
(numbers, sending, events), `openwa.rs` (the client) and `media.rs` (files).

> **Risk.** OpenWA is an unofficial client: WhatsApp can restrict or ban a number that uses it.
> Use dedicated SIMs, let numbers warm up, message people who expect it, and keep a backup
> number per project. Products only see Floor's API, so OpenWA can later be swapped (for
> Meta's official API, say) without product changes.

## Sending

```http
POST {floor}/v1/projects/sl/messages
{ "channel": "whatsapp", "to": "+92 300 1234567", "template": "sl_fault_alert", "lang": "ur",
  "vars": { "1": "SL-GW-0217", "2": 3 }, "idempotency_key": "fault-0217-3" }

→ 202 { "id": "…", "status": "queued", "to": "+923001234567", … }
```

From Rust: `cx.notify(Notification::whatsapp("+923001234567").template("sl_fault_alert")
.var("1", "SL-GW-0217").idempotency_key("fault-0217-3"))`, or `.text("…")`. From the CLI:
`floor messages send sl --whatsapp --to … --text …`.

- **`to`**: a phone number in any common form (`+92 300 1234567`, `923001234567`,
  `03001234567`). Local Pakistani numbers get the country code.
- **Body**: `template` + `vars` (a `whatsapp` template; variables may be named `1`, `2`, … for
  positional values), or plain `text`, up to 4,096 characters.
- **422 at once** when the project has no WhatsApp number, or the template is of another
  channel.
- **Statuses**: `queued` → `sent` (OpenWA took it) → `delivered` → `read`, or `failed`. Each
  change is a `message.status` webhook; statuses only move forward.
- **Recipient checks**: a number that isn't on WhatsApp fails at once ("this number isn't on
  WhatsApp").
- **Retries**: OpenWA being down or the session not ready is retried after 1 min, 5 min, 15 min,
  1 h and 3 h (6 attempts).
- **Not for sign-in codes**: those go by email or SMS.

## Messages that come in

A message to one of the project's numbers is stored in the message log (`direction: "in"`,
`status: "received"`) and reaches the project as a `message.received` event (backends:
`#[event("message.received")]`; webhooks: the same body):

```json
{ "type": "message.received", "data": {
  "id": "0193…", "channel": "whatsapp", "from": "+923001234567", "from_name": "Imran",
  "to": "+923455550977", "number": { "id": "…", "label": "Gate desk" },
  "type": "document", "text": "Guests for Friday", "caption": "Guests for Friday",
  "media": { "id": "0193…", "mimetype": "text/csv", "filename": "guests.csv", "size": 18342 },
  "received_at": "2026-12-14T09:30:12Z" } }
```

- **`type`**: `text`, `image` or `document`; other kinds keep OpenWA's word (`video`,
  `audio`, `voice`, `sticker`, `location`, `contact`, …).
- **`text`**: the message; for media, its caption, and empty when there is none (never a
  `[image]` placeholder). **`caption`** is the caption alone, `null` without one or for text.
- **`media`**: `null` for text. For an image or document Floor keeps the file (below) and gives
  its `id`, `mimetype`, `filename` (documents; `null` for most photos) and `size` in bytes.
  When Floor couldn't keep it, `id` is `null` and `error` says why: `too_large` (over
  `media_max_bytes`), `unavailable` (OpenWA had no file to give) or, for other kinds such as
  voice notes and videos, `not_kept`.
- **Ignored:** group messages, status updates, channels, WhatsApp's own notices and the
  number's own messages.
- **Duplicates:** OpenWA may deliver the same message more than once; it is stored and
  announced once.
- **Senders' ids:** WhatsApp's private `…@lid` ids are turned into the phone number through
  OpenWA when it knows it, else kept as the id.

### Files

Hosts send guest lists (CSV, Excel, PDF, photos), so files hold people's ID numbers and phones.
Floor keeps them private to the project:

- **Fetched on arrival.** OpenWA puts small files in the event itself (base64); for larger
  ones it sends a marker (`omitted`, with `sizeBytes`) and Floor downloads the file from
  OpenWA's `GET /api/sessions/{session}/messages/{chat}/{message}/media`. A file OpenWA says is
  over the cap isn't downloaded at all; a download stops at the cap.
- **Stored sealed.** `notify.media` keeps the bytes encrypted under the project's key
  (`SecretBox`, name `media:{id}`), with the type, a cleaned file name (no path, no control
  characters), the size and a SHA-256.
- **Never a URL.** A file is served only to its own project, through its API (a service token,
  a backend, or an operator session) or the backend's link: another project's id is simply not
  found. Downloads are `Content-Disposition: attachment`, `Cache-Control: private, no-store`,
  `X-Content-Type-Options: nosniff` and `Content-Security-Policy: sandbox`.
- **Kept for a while.** Files are deleted `media_keep_days` (30 by default) after they came in,
  by the hourly `notify.retention` round; the message stays in the log for its own 30 days.
- **Out of the logs.** floord logs a file's message id and the number, never its contents, its
  name or who sent it.

**Reading a file:**

| From | Call |
|---|---|
| A backend (Rust) | `cx.media().get(&id).await?` → `MediaFile { id, mimetype, filename, bytes }`; `cx.media().info(&id)` without the bytes |
| HTTP | `GET /v1/projects/{slug}/messaging/media/{id}` (the bytes) and `…/media/{id}/info` (JSON: `id`, `message_id`, `mimetype`, `filename`, `size`, `created_at`, `expires_at`) |
| Tests | `t.add_media(mimetype, filename, bytes)` returns an id to put in a `t.event("message.received", …)` body ([floor::testing](../crates/floor/src/testing.rs)) |

Over the link a backend reads in 2 MiB parts (`Call::MediaInfo`, `Call::MediaRead`), so files
of any allowed size fit its 4 MiB frames.

## Numbers

A number is a provider: **Messages → Providers → WhatsApp**, or the CLI:

```bash
floor providers add sl openwa --name "Gate desk" --set purpose="Guest invites and replies"
floor providers whatsapp link sl <id>                         # saves the QR code to whatsapp-qr.png
floor providers whatsapp link sl <id> --phone "+92 345 5550977"   # or a pairing code to type
floor providers whatsapp warmup sl <id> --start midnight
floor providers whatsapp show sl <id>
floor providers list sl
```

1. **Add.** Floor creates an OpenWA session (`floor-…`) and registers its signed webhook. To
   keep a phone OpenWA already has linked (one from before WhatsApp was a provider), add the
   number with `--set session=<OpenWA session id>`: no new scan is needed. A session belongs
   to one number, and can't be changed later.
2. **Link.** Scan the QR code from WhatsApp → Settings → Linked devices → Link a device. Or tap
   "Link with phone number instead" and type the 8-character pairing code.
3. **Warm up** for 14 days. The daily cap goes 20, 30, 45, 60, 80, 100, 130, 160, 200, 240,
   280, 320, 360, 400, then the number's full cap (1,000 by default). Days are Pakistan time.
   Before the warm-up starts a linked number may send 20 a day. **Skip warm-up** lifts the cap
   at once, at the risk of a ban.

**Roles.** As for email and SMS: messages go through the `main` number, and the `backup` when
the main can't send (disconnected, paused, out of cap or in quiet hours; a main that is only
pacing is waited for). `off` keeps a number linked but sends nothing. Removing a number logs the
phone out and deletes its OpenWA session; its messages stay in the log.

**What Floor enforces for each number:**
- **Pacing**: 4 to 10 seconds, at random, between two sends.
- **Quiet hours** (on by default): sends only between 08:00 and 22:00 PKT.
- **Daily cap**: extra messages wait in the queue for tomorrow.
- **Failure guard** (on by default): the number pauses when more than 2% of a day's sends (at
  least 20) fail.

**API**, under `/v1/projects/{slug}/messaging/providers/{id}/whatsapp`:

| Call | What |
|---|---|
| `GET` / `PATCH {full_cap?, quiet_hours?, pause_on_failures?}` | The number's state, limits and counts |
| `GET …/link` | Where linking stands, with the QR code as a data URL |
| `POST …/pairing-code {phone}` | A pairing code instead |
| `POST …/warmup {start: "now" \| "midnight", quiet_hours?, pause_on_failures?}`, `…/skip-warmup` | Warm-up |
| `POST …/pause {paused}`, `…/reconnect`, `…/relink` | By hand |

The provider itself (`GET …/providers/{id}`, and the project's provider list) carries the same
state under `whatsapp`.

### States

| Status | Meaning | What to do |
|---|---|---|
| Waiting to link | QR code or pairing code not used yet | Link the phone |
| Connected | Linked, warm-up not started (20 a day) | Set up warm-up |
| Warming up · day n of 14 | Cap rising day by day | — |
| Active | Full cap | — |
| Paused | By hand, or after too many failures | Resume |
| Reconnecting · n of 5 | The phone dropped off; Floor restarts the session every 15 s, 5 times | Check the phone is online |
| Disconnected | Reconnecting gave up | Reconnect now |
| Logged out | WhatsApp unlinked Floor (the phone was offline for ~14 days, or the device was removed) | Link the phone again |
| Banned | WhatsApp restricted the number | Use another number |

Floor follows each session every 15 seconds and immediately on OpenWA's session events.
The phone's link survives restarts: Baileys credentials live in OpenWA's `openwa-data` volume
(back it up with the server). `floor_whatsapp_number_connected` is 1 or 0 per number, and the
built-in alert "WhatsApp number disconnected" fires after 5 minutes at 0.

## Configuration

```toml
[notify.whatsapp]
openwa_url = "http://openwa:2785"
api_key = "…"                 # OpenWA's API_MASTER_KEY; env FLOORD_NOTIFY__WHATSAPP__API_KEY
webhook_secret = "…"          # 16+ characters; signs OpenWA → floord events
callback_url = "http://floord:8080/v1/whatsapp/openwa-events"
media_max_bytes = 16777216    # the largest file Floor keeps (16 MiB; at most 100 MiB)
media_keep_days = 30          # how long files are kept (1 to 365 days)
```

- **Not configured:** without these settings WhatsApp is off, and adding an `openwa` provider
  is refused.
- **OpenWA runs next to floord:** a Podman quadlet on a server (`openwa.service`,
  [server.md](server.md)), or `deploy/compose.yml` in development. It is never published to
  the internet.
- **Events endpoint:** OpenWA posts to `/v1/whatsapp/openwa-events`. That route takes no token;
  it checks the `X-OpenWA-Signature` HMAC-SHA256 of the body instead.
- **OpenWA settings Floor relies on:**
  - `ENGINE_TYPE=baileys`
  - `AUTO_START_SESSIONS=true`
  - `SEND_PACING_ENABLED=false`, because Floor paces and warms up numbers itself
  - `SSRF_ALLOWED_HOSTS`, which must include floord's host

**Development:**
- **Ports:** OpenWA listens on `127.0.0.1:2785`, and `/api/docs` has its full API.
- **Reaching floord:** floord runs on the host, so OpenWA reaches it through
  `host.docker.internal`.

**On a server**, floord's API listens on 127.0.0.1 only. OpenWA's container maps floord's own
hostname to the machine and calls back through the gateway, over TLS:
`callback_url = "https://<floor host>/v1/whatsapp/openwa-events"`.

## Upgrading from a floord with WhatsApp numbers

Before 7 December 2026 numbers were operator-level (`notify.wa_numbers` with a project and a
label); that table was dropped when WhatsApp was taken out. OpenWA keeps its sessions, so a
phone that was linked then is still linked: add it back to its project as a provider with
`--set session=<id>` (OpenWA's `GET /api/sessions` lists them) and it is connected at once.
Its warm-up starts again; skip it if the number was already warmed up.
