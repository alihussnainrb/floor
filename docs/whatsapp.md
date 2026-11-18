# Messaging: WhatsApp

Products send WhatsApp messages with the same messages API as email; Floor picks the number,
paces sends and fails over to backups, and passes replies and delivery receipts back on
webhooks. The phones are linked through **OpenWA** (rmyndharis/OpenWA, MIT), a sidecar on the
Baileys engine that Floor drives over REST and that posts signed events back to floord.

> **Risk.** OpenWA is an unofficial client: WhatsApp can restrict or ban a number that uses it.
> Use dedicated SIMs, let numbers warm up, message people who expect it, and keep a backup
> number per project. Products only see Floor's API, so OpenWA can later be swapped (for
> Meta's official API, say) without product changes.

## Sending

```http
POST {floor}/v1/projects/sl/messages
{ "channel": "whatsapp", "to": "+92 300 1234567", "template": "sl_fault_alert", "lang": "ur",
  "vars": { "device": "SL-GW-0217", "switch": 3 }, "idempotency_key": "fault-0217-3" }

→ 202 { "id": "…", "status": "queued", "to": "+923001234567", … }
```

- **`to`**: a phone number in any common form (`+92 300 1234567`, `923001234567`,
  `03001234567`). Local Pakistani numbers get the country code.
- **Message body**: `template` + `vars` (a WhatsApp template), or plain `text`, up to 4,096
  characters.
- **422 at once** when the project has no WhatsApp number, or the template is an email one.
- **Statuses**: `queued` → `sent` (OpenWA took it) → `delivered` → `read`, or `failed`. Each
  change is a `message.status` webhook; statuses only move forward.
- **Recipient checks**: a number that isn't on WhatsApp fails at once ("this number isn't on
  WhatsApp").
- **Retries**: OpenWA being down or the session not ready is retried after 1 min, 5 min, 15 min,
  1 h and 3 h (6 attempts).

### Replies

A message to one of the project's numbers is stored in the message log (`direction: "in"`,
`status: "received"`) and posted to the project as a `message.received` webhook:

```json
{ "type": "message.received", "data": { "id": "…", "channel": "whatsapp",
  "from": "+923001234567", "from_name": "Imran (crew)", "to": "+923455550977",
  "number": { "id": "…", "label": "SL fault alerts" }, "text": "OK, crew on the way",
  "type": "chat", "media": null, "received_at": "2026-11-18T09:30:12Z" } }
```

- **Ignored:** group messages, status updates and the number's own messages.
- **Duplicates:** OpenWA may deliver the same message more than once; it is stored once.
- **Media:** arrives as its type and file name (`media.mimetype`, `media.filename`). The file
  itself isn't kept yet.

## Numbers

**Messaging → Numbers**, or `floor whatsapp`:

```bash
floor whatsapp add --label "SL fault alerts" --project sl --purpose "Fault alerts and crew replies"
floor whatsapp link <id>                      # saves the QR code to whatsapp-qr.png
floor whatsapp link <id> --phone "+92 345 5550977"   # or a pairing code to type on the phone
floor whatsapp warmup <id> --start midnight
floor whatsapp numbers
```

1. **Add.** Floor creates an OpenWA session and registers its signed webhook.
2. **Link.** Scan the QR code from WhatsApp → Settings → Linked devices → Link a device. Or tap
   "Link with phone number instead" and type the 8-character pairing code.
3. **Warm up** for 14 days. The daily cap goes 20, 30, 45, 60, 80, 100, 130, 160, 200, 240,
   280, 320, 360, 400, then the number's full cap (1,000 by default). Days are Pakistan time.
   Before the warm-up starts a linked number may send 20 a day. **Skip warm-up** lifts the cap
   at once, at the risk of a ban.

**What Floor enforces for each number:**
- **Pacing**: 4 to 10 seconds, at random, between two sends.
- **Quiet hours** (on by default): sends only between 08:00 and 22:00 PKT.
- **Daily cap**: extra messages wait in the queue for tomorrow.
- **Failure guard** (on by default): the number pauses when more than 2% of a day's sends (at
  least 20) fail.
- **Failover**: a project's numbers are tried primary first. A backup is used only when the
  ones before it can't send: disconnected, paused, out of cap or in quiet hours. A primary
  that is only pacing is waited for.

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
(back it up with the server).

## Configuration

```toml
[notify.whatsapp]
openwa_url = "http://openwa:2785"
api_key = "…"                 # OpenWA's API_MASTER_KEY; env FLOORD_NOTIFY__WHATSAPP__API_KEY
webhook_secret = "…"          # 16+ characters; signs OpenWA → floord events
callback_url = "http://floord:8080/v1/whatsapp/openwa-events"
```

- **Not configured:** without these settings WhatsApp is off.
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
`callback_url = "https://<floor host>/v1/whatsapp/openwa-events"`. `install.sh` writes the
hostname into the quadlet ([server.md](server.md)).
