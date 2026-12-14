# Messaging: WhatsApp

Products send WhatsApp messages with the same messages API as email and SMS. Each WhatsApp
number is one of the project's **providers** (kind `whatsapp_cloud`, channel `whatsapp`), a
number on **Meta's WhatsApp Business Cloud API**. Floor talks to Meta's Graph API directly
(`graph.facebook.com`, `v26.0`); there is no other WhatsApp client. Floor sends text and approved
templates, fails over to the backup number, maps Meta's statuses and errors, and passes replies
and the files people send to the project. The code is `crates/notify/src/whatsapp.rs` (numbers,
sending, the webhook) and `media.rs` (files).

## Setting up a number at Meta

Once per business, in [Meta Business Suite](https://business.facebook.com) and
[Meta for Developers](https://developers.facebook.com):

1. **Business portfolio.** Use the business's own Meta business portfolio (Business Settings),
   verified if it will send more than the starting limits.
2. **App.** In Meta for Developers, create an app of type **Business**, linked to that portfolio,
   and add the **WhatsApp** product to it. This creates (or links) a **WhatsApp Business Account**
   (WABA).
3. **Number.** In WhatsApp Manager › Phone numbers, add the number, verify it by SMS or a call,
   and set its display name. A number that is on the WhatsApp app must be deleted from the app
   first. Meta reviews the display name; the number can send while the review is pending.
4. **IDs.** In the app, **Use cases › Connect on WhatsApp › Customise › API Setup**: pick the
   number under **From** and copy its **Phone number ID** (not the phone number) and the
   **Messaging account ID** next to it. An app made for another use case (Facebook Login, say)
   needs the WhatsApp use case added first (**Use cases › Add use case**).

   Meta is splitting the WhatsApp Business Account (WABA) in two: a **Messaging account**
   (templates, billing, webhooks), which keeps the old WABA ID and is what the API takes, and a
   **WhatsApp account** per phone number, with an ID of its own (Business Settings › Accounts ›
   WhatsApp accounts). Floor's `waba_id` is the Messaging account ID; a WhatsApp account's ID
   there is refused ("This API is not supported for this WhatsApp Business Account"), and Floor
   says which one to use.
5. **Permanent token.** In Business Settings › Users › **System users**, add a system user
   (admin), then **Assign assets**: the app, the Messaging account and the WhatsApp account,
   each with full control. **Generate new token** for the app, with expiry **Never** and the permissions
   `whatsapp_business_messaging` and `whatsapp_business_management`. Copy it once: Meta won't show
   it again. (The temporary token on API Setup lasts 24 hours: don't use it.)
6. **App secret.** App settings › Basic › **App secret** (Show). Floor checks every webhook's
   signature with it.
7. **Add the number to Floor** (below). Floor asks Meta about the number with the token before it
   saves anything, subscribes the app to the WABA's webhooks, and shows the **callback URL** and
   **verify token**.
8. **Webhook.** In the app's **WhatsApp › Configuration**, under Webhook, **Edit**: paste the
   callback URL and the verify token, then **Verify and save** (Meta calls Floor's GET challenge;
   the number's page shows it as verified). Under **Webhook fields**, **Subscribe** to `messages`.
   That one field carries incoming messages and the statuses of sent ones.
9. **Templates.** In WhatsApp Manager › **Message templates**, create the templates the product
   sends first (alerts, reminders, invites) in each language, and wait for approval. Use their
   exact name and language code when sending. Variables are `{{1}}`, `{{2}}`, … or named
   (`{{guest_name}}`).
10. **App mode.** Switch the app to **Live** (it needs a privacy policy URL) so webhooks come from
    real users, not only test numbers.

**The 24-hour window.** Meta delivers free text only to someone who messaged the number in the
last 24 hours. Outside the window, only an approved template is delivered: free text fails with
Meta's error 131047, and Floor's message says to send a template instead.

## Adding the number to Floor

**Messages → Providers → WhatsApp → Add**, or the CLI:

```sh
floor providers add sac whatsapp_cloud --name "Gate desk" \
  --set phone_number_id=106540352242922 --set waba_id=102290129340398 \
  --set "purpose=Guest lists and alerts" \
  --secret access_token --secret app_secret        # asked for, or read from stdin
floor providers whatsapp show sac <id>             # state, callback URL and verify token
floor providers whatsapp check sac <id>            # ask Meta again now
```

| Setting | | |
|---|---|---|
| `phone_number_id` | required | WhatsApp › API Setup (digits) |
| `waba_id` | required | the Messaging account ID next to the phone number ID in API Setup: the WhatsApp Business Account ID (digits) |
| `access_token` | secret, required | the system user's permanent token |
| `app_secret` | secret, required | App settings › Basic |
| `verify_token` | optional | what Meta sends back on the GET challenge; Floor makes one (`floor_…`) if it's left out, and keeps it on later changes |
| `purpose` | optional | what the number is for |

- **Checked before saving.** Floor reads the number from Graph with the token and checks that it
  belongs to the WABA. A token Meta refuses, a wrong id or a number in another WABA is a 422 with
  Meta's reason (the token is never in it). When Meta won't show the token the phone number or the
  account (its code 100, or a permission error), which can be a wrong id or a token that wasn't
  given that account, Floor says which setting it was and what to check; Meta being unreachable is a 502. The same number can
  be in one project only (409).
- **Secrets.** The token and app secret are sealed with the project's key (`provider:{id}`),
  never returned by the API, never logged, and taken out of any Graph error text before it is
  stored or shown.
- **State.** Floor asks Meta about each number every 30 minutes and on **Check with Meta**:
  `connected`, `pending` (not registered or verified yet), `flagged` (low quality; still
  sends), `restricted` (Meta stopped it, or it moved), `unreachable` (the token or ids no longer
  work). The page also shows the display name and its review, the quality rating, when Meta last
  verified the callback URL, when the app was subscribed, and the last webhook.
- **Removing** a number stops Floor sending from it and answering its webhooks. Nothing changes at
  Meta, and its messages and files stay in the log.

## Sending

```http
POST {floor}/v1/projects/sac/messages
{ "channel": "whatsapp", "to": "+92 300 1234567", "template": "guest_alert", "lang": "en",
  "vars": { "1": "Gate 2", "2": "Imran" }, "idempotency_key": "alert-0217" }

→ 202 { "id": "…", "status": "queued", "to": "+923001234567", … }
```

From Rust: `cx.notify(Notification::whatsapp("+923001234567").template("guest_alert").lang("en")
.var("1", "Gate 2").idempotency_key("alert-0217"))`, or `.text("…")`. From the CLI:
`floor messages send sac --whatsapp --to … --template guest_alert --var 1=… --lang en`.

- **`to`**: a phone number in any common form (`+92 300 1234567`, `923001234567`,
  `03001234567`). Local Pakistani numbers get the country code.
- **Text** (`text`, up to 4,096 characters, or a Floor `whatsapp` template's text): sent as a
  WhatsApp text message. It is delivered only inside the 24-hour window.
- **Template** (`template` with `vars`): the name of a template **approved in WhatsApp Manager**
  (lower-case letters, digits and `_`) and its language (`lang`, `en` by default; Meta's codes,
  such as `en`, `en_US`, `ur`). Variables named `1`, `2`, … are sent in order; other names are
  sent as named parameters. Line breaks and tabs in values are turned into spaces (Meta refuses
  them), and an empty value is refused. If the project also keeps a Floor template of that name,
  its text is shown in the message log; otherwise the log shows `[name · lang]` and the values.
- **422 at once** when the project has no WhatsApp number, or the name is of another channel's
  template.
- **Statuses**: `queued` → `sent` (Meta took it) → `delivered` → `read`, or `failed`, from Meta's
  status webhooks. Each change is a `message.status` webhook; statuses only move forward.
- **Meta's errors** become a sentence that says what to do, for example:
  - 131047: more than 24 hours since the person last wrote: send a `template` instead of text;
  - 131026: the number isn't on WhatsApp or can't receive this message;
  - 132000, 132001: the template's variables don't match, or no template of that name and
    language is approved;
  - 131049, 131050: Meta held back a marketing message, or the person stopped them;
  - 190: the access token expired or was revoked.
- **Retries**: Meta being unreachable, a 5xx, rate limits (130429, 131056, 80007, 4), a token or
  permission problem (190, 10, 200) and Meta's temporary errors are retried after 1 min, 5 min,
  15 min, 1 h and 3 h (6 attempts), through the backup number when there is one. Everything else
  fails at once. `idempotency_key` makes a repeated send return the first message.
- **Not for sign-in codes**: those go by email or SMS.

## The webhook

Meta calls `https://<floor host>/v1/whatsapp/webhook/{provider id}`:

- **GET** (the challenge): Floor answers `hub.challenge` as text when `hub.mode` is `subscribe`
  and `hub.verify_token` matches the number's token (compared in constant time), else 403.
- **POST** (events): Floor checks `X-Hub-Signature-256` (`sha256=` and the hex HMAC-SHA256 of the
  raw body, with the app secret) and answers 401 when it's missing or wrong, 404 for an unknown
  provider, else 200. Each change is routed by its `metadata.phone_number_id` to the project that
  owns that number. A change for another Floor number is only taken if the signature also checks
  with that number's own app secret.
- The route takes no Floor token and isn't in the audit log; floord logs the number's provider id,
  never a message, a name or a phone number.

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

- **`type`**: `text`, `image` or `document`; other kinds keep Meta's word (`video`, `audio`,
  `voice`, `sticker`, `location`, `contacts`, `interactive`, `button`, …).
- **`text`**: the message (or a button's or list reply's title); for media, its caption, and
  empty when there is none. **`caption`** is the caption alone, `null` without one or for text.
- **`from`**: the sender's number with a `+`; for people Meta only names by their business-scoped
  user id, that id. **`from_name`**: their WhatsApp profile name. **`to`**: the number as Meta
  shows it.
- **`media`**: `null` for text. For an image or document Floor keeps the file (below) and gives
  its `id`, `mimetype`, `filename` (documents; `null` for most photos) and `size` in bytes.
  When Floor couldn't keep it, `id` is `null` and `error` says why: `too_large` (over
  `media_max_bytes`), `unavailable` (Meta had no file to give) or, for other kinds such as
  voice notes and videos, `not_kept`.
- **Ignored:** group messages, reactions, Meta's system notices and other webhook fields.
  A payload with statuses only updates those messages.
- **Duplicates:** Meta may deliver the same webhook more than once; each message (by its `wamid`)
  is stored and announced once.

### Files

Hosts send guest lists (CSV, Excel, PDF, photos), so files hold people's ID numbers and phones.
Floor keeps them private to the project:

- **Fetched on arrival** through Graph: `GET /{media id}` gives a short-lived URL, its type and
  size; Floor downloads it with the number's token. A file Meta says is over the cap isn't
  downloaded at all, and a download stops at the cap. Floor only follows URLs on Meta's own hosts
  over HTTPS (`*.fbsbx.com`, `*.facebook.com`, `*.fbcdn.net`, `*.whatsapp.net`).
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

## Configuration

Nothing is needed: WhatsApp is always available. The optional settings:

```toml
[notify.whatsapp]
graph_url = "https://graph.facebook.com"   # tests point this at a fake Graph
graph_version = "v26.0"
media_max_bytes = 16777216                 # the largest file Floor keeps (16 MiB; at most 100 MiB)
media_keep_days = 30                       # how long files are kept (1 to 365 days)
```

The callback URL is built from `server.public_url`, so that must be the address Meta can reach
(on a server, `https://<FLOOR_HOST>`). Older `[notify.whatsapp]` keys from OpenWA (`openwa_url`,
`api_key`, `webhook_secret`, `callback_url`) are ignored.

## Upgrading from OpenWA numbers

Until December 2026 numbers were phones linked through OpenWA, an unofficial client. Migration
`20261215000001_whatsapp_cloud` turns every `openwa` provider **off** and keeps it, and keeps
`notify.wa_numbers`, the message log and stored files: nothing is deleted. Those providers no
longer show in the console and send nothing. Add each number again as a `whatsapp_cloud`
provider once it is registered with the Cloud API (a number moves from the WhatsApp app to the
Cloud API by deleting its WhatsApp account in the app, then adding it in WhatsApp Manager).

On a server, an existing `openwa.service` and its `openwa-data` volume are left alone by
`install.sh`; see [server.md](server.md) for removing them by hand.
