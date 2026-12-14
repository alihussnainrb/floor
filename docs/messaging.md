# Messaging: email, SMS, WhatsApp and push

(Push devices and receipts: [push.md](push.md). WhatsApp numbers, replies and the files that
come in: [whatsapp.md](whatsapp.md). The public page is `site/docs/services/messages.md`.)

Products send email, SMS, WhatsApp and push through Floor instead of each running its own sender. Floor
keeps the wording in templates (English and Urdu), queues each message, sends it through the
project's **provider** for that channel, retries what can be retried, and logs everything for
30 days. The code is `crates/notify`; its tables are the `notify` schema.

## Sending

```http
POST {floor}/v1/projects/sl/messages
Authorization: Bearer <service token or operator session>

{ "to": "crew.lahore@example.com", "template": "sl_fault_alert", "lang": "ur",
  "vars": { "device": "SL-GW-0217", "switch": 3, "site": "Gulberg III" },
  "idempotency_key": "fault-0217-3" }

→ 202 { "id": "…", "status": "queued", "subject": "…", "events": [ … ], … }
```

- **`channel`**: `email` (the default), `sms`, `whatsapp` or `push`.
- **`to`**: an address; a phone number with its country code (`+923001234567`, or `0092…`);
  or for push `user:<id>` or one device's token ([push.md](push.md)).
- **`template` + `vars`**, or **`subject` + `text`** (email: also `html`; push: also `data`).
  SMS and WhatsApp need only `text`.
- **`lang`**: `en` or `ur`. Defaults to English, else the template's only language.
- **`from`**: email only. An address on the main provider's domain; defaults to the provider's
  `from_email`. With built-in email, one of the project's senders, then Floor's.
- **`idempotency_key`**: sending the same key again returns the first message with `200`
  instead of sending twice.
- **Refused at once** (`422`, nothing queued): an unknown template or one of another channel, a
  missing required variable, a `from` the project may not use, an SMS for a project with no SMS
  provider or WhatsApp with no WhatsApp number, a project past its built-in email allowance, a phone number without its country
  code, a push to a person with no active device, an SMS over 1,600 characters.

From Rust: `cx.notify(Notification::email(to) | ::sms(to) | ::whatsapp(to) | ::push(to) …)`
([framework.md](framework.md)). From the CLI: `floor messages send sl --to … [--sms | --whatsapp | --push]`.

Statuses: `queued` → `sent` (the provider took it), or `failed`. Push goes on to `delivered`;
WhatsApp to `delivered` and `read`.
Each change reaches the project's backend as a `message.status` webhook
([webhooks.md](webhooks.md)):

```json
{ "type": "message.status", "data": { "id": "…", "channel": "email", "to": "…",
  "status": "failed", "error": "permanent error (550): 5.1.1 no such user",
  "template": "sl_fault_alert", "idempotency_key": "fault-0217-3" } }
```

## Providers

Each project adds the services its messages go out through (`notify.providers`,
`crates/notify/src/providers.rs`). The senders are in `drivers.rs`.

| Channel | Kind | How Floor sends |
|---|---|---|
| Email | `smtp` | The project's SMTP server (`tls`, `starttls` or `none`), through lettre |
| Email | `resend` | Resend's API, with the message id as its idempotency key |
| Email | `ses` | Amazon SES API v2, signed with SigV4 |
| Email | `postmark` | Postmark's API, with an optional message stream |
| SMS | `twilio` | Twilio's Messages API, from a number or a messaging service |
| SMS | `vonage` | Vonage's SMS API; non-ASCII text goes as `unicode` |
| SMS | `webhook` | "Your own endpoint": a signed JSON POST (below) |
| WhatsApp | `whatsapp_cloud` | A number on Meta's WhatsApp Business Cloud API (Graph): text in the 24-hour window, approved templates outside it, statuses and replies from Meta's signed webhook ([whatsapp.md](whatsapp.md)) |
| Push | `expo` | Expo's push service, with the project's access token if it has one |
| Push | `fcm` | Firebase Cloud Messaging v1, with an OAuth token made from the service account (RS256 JWT) |
| Push | `apns` | Apple's HTTP API, with a provider token (ES256 JWT from the `.p8` key, reused for 50 minutes) |

The settings and secrets of each kind are in the table on the public page. Floor checks them
when they're saved: SMTP's port and host, an AWS region, a Twilio SID (`AC…`) and a `+` number,
the webhook's `https://` URL, that the Firebase key is a service account's JSON (its
`project_id` and `client_email` become settings), and that the Apple key is a P-256 `.p8`.

**Roles.**
- **Email, SMS and WhatsApp** send through the channel's `main`, then its `backup` when the main can't be
  reached. A channel has at most one of each (unique indexes).
- **Push** has no backup. Each device token has a kind (`expo`, `fcm`, `apns`) and goes through
  the project's main provider of that kind; a project has one main per kind.
- **`off`** keeps a provider but sends nothing through it.
- **A new provider** without a role is the main if the channel (for push: the kind) has none,
  else the backup if it has none, else off. Asking for `main` makes the old main the backup
  and turns the old backup off. Removing a main makes the backup the main.
- **At most** 30 providers per project.

**Secrets.** Settings that aren't secret (addresses, hosts, account ids) are stored as JSON
and returned. Secrets are one JSON object sealed under the master key (`SecretBox`, name
`provider:{id}`), never returned: the API lists only which ones are set. A change that leaves a
secret out keeps it; an empty value removes it. A webhook provider saved without a
`signing_secret` gets a `whsec_…` one.

**Checks.** On save, Floor asks the provider whether it can use it without sending anything
(SMTP's handshake, Resend's domains, Postmark's server, SES's account, Twilio's account,
Vonage's balance, a Firebase or Apple token, whether a WhatsApp number is linked) and notes the answer as `checked_at` /
`check_error`. Webhook and Expo providers have nothing to ask. **Send test** sends one real
message through a provider, whatever its role, logs it, and notes the result the same way.

**API and CLI.**

| Call | CLI |
|---|---|
| `GET /v1/projects/{slug}/messaging`: providers, `builtin_email` (available, from, used this month, monthly limit), `builtin_push` | `floor providers list sl` |
| `POST /v1/projects/{slug}/messaging/providers` `{kind, name?, role?, settings, secrets}` | `floor providers add sl <kind> --set k=v --secret name --secret-file name=path [--role …]` |
| `PATCH …/providers/{id}`: name, role, settings (all of them, replaced), secrets (those named) | `floor providers update sl <id> …` |
| `POST …/providers/{id}/test` `{to}` | `floor providers test sl <id> --to …` |
| `DELETE …/providers/{id}` | `floor providers remove sl <id>` |

The CLI never takes a secret as an argument: `--secret` asks for it (or reads stdin), and
`--secret-file` reads a file.

### Your own endpoint (SMS)

Floor POSTs each SMS as JSON:

```http
POST https://sms.example.com/floor
Floor-Signature: t=1765100000,v1=<hex HMAC-SHA256(signing_secret, "{t}.{body}")>
Content-Type: application/json

{ "id": "0193…", "project": "sl", "channel": "sms", "to": "+923001234567", "text": "…" }
```

2xx takes it (an `{"id": "…"}` in the answer is kept as the provider's reference); 429 and 5xx
are retried; other 4xx fail it. Plain `http://` is accepted only for `localhost` in debug
builds.

### Private networks

Projects choose SMTP hosts and webhook URLs, so floord sends to them only when they resolve to
public addresses (SMTP: looked up before connecting; webhooks: a resolver that refuses private
addresses, and no redirects). `webhooks.allow_private_endpoints` lifts this, for development.
The other providers are fixed public hosts.

## Failures and retries

Each driver answers `Accepted` or a `Failure` (`drivers.rs`):

| Failure | When | What happens |
|---|---|---|
| `Transient` | Can't connect, timeouts, 429, 5xx, and 401/403 (keys may be fixed meanwhile); SMTP 4xx; Vonage's throttling, internal and credential codes | The backup is tried at once. When none took it, the message goes back in the queue after 1 min, 5 min, 15 min, 1 h and 3 h; it fails after 6 attempts |
| `Permanent` | The message itself: a bad number, other 4xx, SMTP 5xx | Fails at once, without the backup |
| `Bounce` | SMTP 550, 551 or 553; Postmark's inactive recipient | Fails, and the address goes on the suppression list |
| `Gone` | Firebase `UNREGISTERED` / `NOT_FOUND`, Apple 410 or `BadDeviceToken`, Expo `DeviceNotRegistered` | That device fails and is turned off ([push.md](push.md)) |

- **Suppressions**: email to a suppressed address fails when it's queued, without contacting
  anyone. `floor email suppressions` lists them; `floor email unsuppress <address>` lifts one.
  Bounces that a provider reports later, after accepting the mail, aren't read yet.
- **Manual retry**: a failed message can be retried from the log, with fresh attempts.
- **A provider removed** while a message waits: the message fails ("the project has no …
  provider any more").
- **Giving up**: anything still queued 48 hours after it was created fails.
- The message records the provider it went through (`provider_id`) and the provider's
  reference (`provider_ref`), and its timeline notes each provider tried.

## Built-in email

A project with no email provider sends through Floor's own SMTP relay, so a new product can
send before it signs up anywhere:

- **From**: a sender of the project's own (a domain added for it on **Email domains**), else
  Floor's sending domain.
- **Allowance**: `notify.builtin_monthly` messages per project per month (default 1,000;
  `0` makes every project bring its own). Messages that use it are marked `builtin`, and the
  count is this month's `builtin` messages. Past it, sends are refused with a pointer to
  Messages › Providers.
- **Once the project adds an email provider**, built-in email isn't used. Messages already
  queued as built-in still go through the relay.
- **Without `smtp_url`**, built-in email is off: those messages wait in the queue, and the
  overview says it isn't available.

Expo push works the same way: a project without an Expo provider uses Floor's own Expo access
(`[notify.push]`), if floord has one.

### Sending domains and senders

The relay's domains are also Floor's own mail (invites, sign-in links, password resets), and
are managed by super admins on **Messages › Email domains**:

```bash
floor email add-domain street-lights.example.com --project sl     # prints the DNS records
floor email add-sender alerts@street-lights.example.com --name "Street Lights"
floor email check-domain street-lights.example.com
floor email status
```

Adding a domain makes a 2048-bit DKIM key (sealed under the master key) and lists three TXT
records:

| Record | Name | Value |
|---|---|---|
| SPF | `<domain>` | `v=spf1 include:<relay's SPF domain> ~all` |
| DKIM | `floor._domainkey.<domain>` | `v=DKIM1; k=rsa; p=<public key>` |
| DMARC | `_dmarc.<domain>` | `v=DMARC1; p=quarantine; rua=mailto:<notify.dmarc_rua>` |

- **Checks**: Floor looks these up every 10 minutes (`notify.dns-checks` in the platform task
  log) and on **Check now**.
- **Paused domains**: until SPF and DKIM pass, built-in mail from a project's domain waits in
  the queue as "paused until SPF and DKIM pass". It goes out on its own once they do. A pause
  doesn't use up attempts.
- **Floor's own domains** (added without a project) send straight away: the relay checks and
  signs them. Floor adds its own DKIM signature once `floor._domainkey` is in DNS, and not
  before, so mail never carries a signature that fails.

A project's own email provider signs and checks its own domains; Floor doesn't add DKIM to mail
that goes through one.

## Templates

Templates belong to a project and are saved in versions; each save is the next version, and
messages record which version they used.

```bash
floor templates put sl sl_fault_alert --file sl_fault_alert.json
floor templates test sl sl_fault_alert --to you@example.com     # sample values
floor templates list
```

```json
{
  "channel": "email",
  "description": "A switch or gateway stopped answering",
  "content": {
    "en": { "subject": "Fault at {{device}}", "text": "Switch {{switch}} at {{device}} is not responding.",
            "html": "<p>Switch {{switch}} at <b>{{device}}</b> is not responding.</p>" },
    "ur": { "subject": "{{device}} پر خرابی", "text": "{{device}} پر سوئچ {{switch}} جواب نہیں دے رہا۔" }
  },
  "variables": [ { "name": "device", "required": true, "sample": "SL-GW-0217" },
                 { "name": "switch", "required": true, "sample": "3" } ]
}
```

- **`channel`** is `email`, `sms`, `whatsapp` or `push`, and can't change once saved. A template is sent
  only on its own channel. Email versions need a `subject`; SMS and WhatsApp use only `text`; push uses
  `subject` as the title.
- **`{{name}}`** is a variable. Values are HTML-escaped in the HTML body, and unknown names
  become empty. Required variables must be present and non-empty.
- **Without an HTML version** the email is plain text. With one, it's sent with both.
- **SMS length**: at most 1,600 characters. The console's editor counts characters and parts
  (160 per SMS, 153 per part, for GSM text; 70 and 67 otherwise).

## Configuration

```toml
[notify]
smtp_url = "smtps://USER:PASS@email-smtp.ap-southeast-1.amazonaws.com:465"   # env: FLOORD_NOTIFY__SMTP_URL
relay = "Amazon SES · ap-southeast-1"   # shown in the console
spf_include = "amazonses.com"           # for the SPF record domains are asked to add
dmarc_rua = "dmarc@example.com"
enforce_dns = true                      # default; development turns it off
builtin_monthly = 1000                  # built-in emails per project per month; 0: none

[notify.push]                           # Floor's own Expo access; see push.md
expo_url = "https://exp.host"

[notify.whatsapp]                       # optional: Meta's Graph API and kept files; see whatsapp.md
graph_version = "v26.0"
```

- **The relay** is Floor's only: it carries Floor's own mail and projects' built-in email.
  Projects' providers need no config here.
- **Resend as the relay**: `smtp_url = "smtps://resend:<API key>@smtp.resend.com:465"`,
  `relay = "Resend"`. Leave `spf_include` unset; Resend sends from its own servers.
- **Without `smtp_url`**: Floor's own email and built-in email are off.

**Development:**
- **Mailpit catches everything.** `deploy/compose.yml` runs Mailpit, and `floord.dev.toml`
  sends to it (`smtp://127.0.0.1:1025`). Open http://127.0.0.1:8025 to read each email with its
  headers and DKIM signature. A project's `smtp` provider can point at it too, with
  `webhooks.allow_private_endpoints` on.
- **Test domains:** use a reserved `.test` domain, such as `street-lights.floor-dev.test`.

## Console

**Messages** has these pages:
- **Providers**: a section per channel with each provider's logo, role and last check; add,
  edit (`/p/{slug}/messages/providers/new[/kind]`, `/providers/{id}`), send test, make main or
  backup, remove. Email shows the built-in allowance while the project has no provider.
- **Templates**: the list, an editor with English and Urdu side by side, previews filled from
  the sample values (SMS counts characters and parts), variables, send test, and save as the
  next version.
- **Message log**: filtered by status, with each message's timeline, the provider it went
  through, bodies and retry.
- **Email domains** (super admins): the relay, today's sends, failure rate and suppressions;
  domains with their SPF/DKIM/DMARC state and the records to add; senders.

## Inside floord

- Messages, templates, providers, domains, senders and suppressions live in the `notify`
  schema.
- A worker claims due email and SMS (`FOR UPDATE SKIP LOCKED`, 16 at a time) and sends them
  concurrently; push has its own worker ([push.md](push.md)). Several floord processes can
  share the queue. Built-in email waits while Floor has no relay.
- Firebase and Apple access tokens are cached per provider, and dropped when the provider
  changes or a provider answers that the token is no good.
- A message stuck mid-send for 5 minutes is put back in the queue.
- Messages older than 30 days are removed hourly (`notify.retention`), and so are files that
  came in with WhatsApp messages once past `media_keep_days` ([whatsapp.md](whatsapp.md)).
- Sign-in codes ([auth.md](auth.md)) and ops alerts ([observability.md](observability.md)) are
  ordinary messages through the same providers.
