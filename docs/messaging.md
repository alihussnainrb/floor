# Messaging: email

(WhatsApp: [whatsapp.md](whatsapp.md). Push notifications: [push.md](push.md).)

Products send email through Floor instead of each running its own mailer. Floor keeps the
wording in templates (English and Urdu), signs every message with the sending domain's DKIM
key, hands it to one SMTP relay, retries what can be retried, and logs everything for 30 days.
WhatsApp (through OpenWA) uses the same API and log; see [whatsapp.md](whatsapp.md).

## Sending

```http
POST {floor}/v1/projects/sl/messages
Authorization: Bearer <service token or operator session>

{ "to": "crew.lahore@example.com", "template": "sl_fault_alert", "lang": "ur",
  "vars": { "device": "SL-GW-0217", "switch": 3, "site": "Gulberg III" },
  "idempotency_key": "fault-0217-3" }

→ 202 { "id": "…", "status": "queued", "subject": "…", "events": [ … ], … }
```

- **`template` + `vars`**, or **`subject` + `text`** (and optionally `html`) for one-off mail.
- **`lang`**: `en` or `ur`. Defaults to English, else the template's only language.
- **`from`**: one of the project's sender addresses. Defaults to the project's first sender, then
  the platform's.
- **`idempotency_key`**: sending the same key again returns the first message with `200`
  instead of sending twice.
- **Errors**: a missing required variable, an unknown template, or a From address the project
  may not use answers `422` and nothing is queued.

Statuses: `queued` → `sent` (the relay accepted it), or `failed`. Each change reaches the
project's backend as a `message.status` webhook ([webhooks.md](webhooks.md)):

```json
{ "type": "message.status", "data": { "id": "…", "channel": "email", "to": "…",
  "status": "failed", "error": "permanent error (550): 5.1.1 no such user",
  "template": "sl_fault_alert", "idempotency_key": "fault-0217-3" } }
```

### Retries and bounces

- **Temporary refusals** (4xx) and connection problems are retried after 1 min, 5 min, 15 min,
  1 h and 3 h (6 attempts), then the message fails.
- **Permanent refusals** (5xx) fail at once. When the relay says the recipient doesn't exist
  (550, 551, 553), the address goes on the **suppression list** and later sends to it fail
  immediately, without contacting the relay.
- **Suppressions** are lifted by hand once the address works again. Bounces that a relay
  reports after accepting mail (SES/Brevo notifications) aren't read yet.
- **Manual retry**: a failed message can be retried from the log, with a fresh set of attempts.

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

- **`{{name}}`** is a variable. Values are HTML-escaped in the HTML body, and unknown names
  become empty.
- **Required variables** must be present and non-empty.
- **Without an HTML version** the email is plain text. With one, it is sent as
  `multipart/alternative`.

## Sending domains and senders

Each product sends from its own subdomain (`street-lights.example.com`). The platform's own
mail (invites, password resets) uses a domain without a project.

```bash
floor email add-domain street-lights.example.com --project sl     # prints the DNS records
floor email add-sender alerts@street-lights.example.com --name "Street Lights"
floor email check-domain street-lights.example.com
floor email status
```

Adding a domain makes a 2048-bit DKIM key (sealed under the master key) and lists three TXT
records to add in Cloudflare:

| Record | Name | Value |
|---|---|---|
| SPF | `<domain>` | `v=spf1 include:<relay's SPF domain> ~all` |
| DKIM | `floor._domainkey.<domain>` | `v=DKIM1; k=rsa; p=<public key>` |
| DMARC | `_dmarc.<domain>` | `v=DMARC1; p=quarantine; rua=mailto:<notify.dmarc_rua>` |

- **Checks**: Floor looks these up every 10 minutes (`notify.dns-checks` in the platform task
  log) and on **Check now**.
- **Paused domains**: until SPF and DKIM pass, mail from a project's domain waits in the queue
  as "paused until SPF and DKIM pass". It goes out on its own once they do. A pause doesn't use
  up attempts. The records prove the team owns the domain, so nobody sends as someone else's.
- **Floor's own domains** (added without a project, by a super admin) send straight away: the
  relay checks and signs them (Resend and SES won't send from a domain you haven't verified
  with them). Floor adds its own DKIM signature once `floor._domainkey` is in DNS, and not
  before, so mail never carries a signature that fails.

## Configuration

```toml
[notify]
smtp_url = "smtps://USER:PASS@email-smtp.ap-southeast-1.amazonaws.com:465"   # env: FLOORD_NOTIFY__SMTP_URL
relay = "Amazon SES · ap-southeast-1"   # shown in the console
spf_include = "amazonses.com"           # for the SPF record domains are asked to add
dmarc_rua = "dmarc@example.com"
enforce_dns = true                      # default; development turns it off
```

- **Resend**: `smtp_url = "smtps://resend:<API key>@smtp.resend.com:465"`, `relay = "Resend"`.
  Resend sends from its own servers (the `send.<domain>` records it asks for), so leave
  `spf_include` unset; any SPF record on the domain then counts.
- **Relays**: any SMTP relay works (Resend, SES, Brevo, Zoho). Swapping one is a config change, because
  Floor does the DKIM signing itself.
- **Without `smtp_url`**: email is off and messages stay queued.

**Development:**
- **Mailpit catches everything.** `deploy/compose.yml` runs Mailpit, and `floord.dev.toml`
  sends to it (`smtp://127.0.0.1:1025`). Open http://127.0.0.1:8025 to read each email with its
  headers and DKIM signature. Nothing leaves the machine.
- **Test domains:** use a reserved `.test` domain, such as `street-lights.floor-dev.test`.

## Console

**Messaging** has three tabs:
- **Templates**: the list, an editor with English and Urdu side by side, previews filled from
  the sample values, variables, send test, and save as the next version.
- **Message log**: filtered by status, with each message's timeline, bodies and retry.
- **Email senders**: the relay, today's sends, failure rate and suppressions. Also domains
  with their SPF/DKIM/DMARC state and the records to add, plus senders.

## Inside floord

- Messages, templates, domains, senders and suppressions live in the `notify` schema.
- A worker claims due email (`FOR UPDATE SKIP LOCKED`, 16 at a time) and sends concurrently
  through a pooled lettre transport. Several floord processes can share the queue.
- A message stuck mid-send for 5 minutes is put back in the queue.
- Messages older than 30 days are removed hourly (`notify.retention`).
