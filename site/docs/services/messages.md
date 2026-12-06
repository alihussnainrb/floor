---
title: "Email, SMS and push"
description: "Send email, SMS and push notifications from a backend with one call, through the providers the project adds: SMTP, Resend, SES, Postmark, Twilio, Vonage, Expo, Firebase and Apple."
---

This page shows how a backend sends a message through Floor, how the project's providers carry it, and how templates work. You need a backend (see [Your first backend](/docs/start/first-backend)) and, for SMS and native push, a provider of the project's own.

Floor sends every message for the product: it fills the template, queues the message, sends it through the project's provider for that channel, retries what can be retried, and keeps a log for 30 days. One call covers all three channels:

| Channel | Goes through | `to` |
|---|---|---|
| Email | the project's email provider: SMTP, Resend, Amazon SES or Postmark. Without one, Floor's built-in email, for getting started | an address |
| SMS | the project's SMS provider: Twilio, Vonage, or its own HTTPS endpoint | a phone number with its country code, `+923001234567` |
| Push | Expo, Firebase Cloud Messaging or Apple, by the kind of each device's token | `user:<id>`, or one device's push token |

## 1. Add the project's providers

Each channel sends through its **main** provider. Email and SMS can have a **backup** too: when the main can't be reached (it times out, or answers that it's busy or down), the message goes through the backup instead. A provider can also be **off**: kept, but sending nothing.

In the console: the project's **Messages › Providers**, a section per channel. **Add provider**, choose the service, fill in its settings, then **Send test** to check it works. Keys are kept encrypted and are never shown again; to change one, type the new value.

From the command line, secrets are asked for (or read from stdin), never given as arguments:

```bash
floor providers add sl resend --set from_email=alerts@street-lights.example.com --set "from_name=Street Lights" --secret api_key
floor providers add sl twilio --set account_sid=AC… --set from=+15017122661 --secret auth_token
floor providers add sl fcm --secret-file service_account=firebase-key.json
floor providers list sl
floor providers test sl <id> --to you@example.com
floor providers update sl <id> --role backup
```

A new provider becomes the channel's main if it has none, else its backup if it has none, else it's added off; `--role` (or the role in the console) chooses otherwise. Removing the main makes the backup the main. A channel with a backup but no main sends through the backup alone.

| Service | Settings | Secret |
|---|---|---|
| `smtp` | `host`, `port`, `security` (`starttls`, `tls` or `none`), `username`, `from_email`, `from_name`, `reply_to` | `password` |
| `resend` | `from_email`, `from_name`, `reply_to` | `api_key` |
| `ses` | `region`, `access_key_id`, `from_email`, `from_name`, `reply_to`, `configuration_set` | `secret_access_key` |
| `postmark` | `from_email`, `from_name`, `reply_to`, `message_stream` | `server_token` |
| `twilio` | `account_sid`, and `from` (a Twilio number) or `messaging_service_sid` | `auth_token` |
| `vonage` | `api_key`, `from` | `api_secret` |
| `webhook` | `url` (HTTPS) | `signing_secret` |
| `expo` | | `access_token`, only with Expo's enhanced push security on |
| `fcm` | (read from the key) | `service_account`: the service account's JSON key |
| `apns` | `team_id`, `key_id`, `bundle_id`, `environment` (`production` or `sandbox`) | `private_key`: the `.p8` auth key |

**Email without a provider.** A new project's email goes out through Floor's built-in email, from Floor's own sending domain, up to 1,000 messages a month (the operator sets the number with `notify.builtin_monthly`). It's for getting started: add a provider before the product goes live. Once the project has an email provider, the built-in email isn't used.

**SMS through your own endpoint.** For a gateway Floor doesn't know, choose **Your own endpoint**. Floor posts each SMS to the URL as JSON:

```http
POST https://sms.example.com/floor
Floor-Signature: t=1765100000,v1=5f0c…
Content-Type: application/json

{ "id": "0193…", "project": "sl", "channel": "sms", "to": "+923001234567", "text": "Your code is 123456" }
```

`v1` is the hex HMAC-SHA256 of `t`, a dot and the body, keyed with the signing secret; check it, and refuse a `t` more than five minutes old. Answer 2xx to say the SMS was taken, optionally with `{"id": "…"}`, your own reference, which the log keeps. Answer 4xx to fail it, 5xx or 429 to have it retried.

## 2. Write a template

Templates belong to a project and keep the wording out of your code. Each has an English and an Urdu version (or one of them), and `{{name}}` variables. For street-lights' fault alert, `sl_fault_alert.json`:

```json
{
  "channel": "email",
  "description": "A switch or gateway stopped answering",
  "content": {
    "en": { "subject": "Fault at {{device}}",
            "text": "Switch {{switch}} at {{device}} is not responding.",
            "html": "<p>Switch {{switch}} at <b>{{device}}</b> is not responding.</p>" },
    "ur": { "subject": "{{device}} پر خرابی",
            "text": "{{device}} پر سوئچ {{switch}} جواب نہیں دے رہا۔" }
  },
  "variables": [ { "name": "device", "required": true, "sample": "SL-GW-0217" },
                 { "name": "switch", "required": true, "sample": "3" } ]
}
```

```bash
floor templates put sl sl_fault_alert --file sl_fault_alert.json
floor templates test sl sl_fault_alert --to you@example.com      # sends it with the sample values
```

- **`channel`** is `email`, `sms` or `push`, and a template is sent only on its own channel. An email version needs a `subject`; an SMS one only `text`; a push one uses `subject` as the title.
- **SMS length.** An SMS is at most 1,600 characters. Plain Latin text fits 160 characters in one SMS (153 a part when longer); Urdu and other scripts fit 70 (67), and providers charge per part. The template editor counts them.
- **Variables.** Values are HTML-escaped in the HTML body. A required variable must be present and non-empty; an unknown name becomes empty.
- **HTML.** Without an `html` version the email is plain text; with one, it's sent with both.
- **Versions.** Each save is the next version, and every message records the version it used.

In the console: the project's **Messages › Templates**, with English and Urdu side by side, a preview from the sample values, and send test.

## 3. Send it from the backend

```rust
use floor::prelude::*;

let sent = cx
    .notify(
        Notification::email("crew.lahore@example.com")
            .template("sl_fault_alert")
            .lang("ur")
            .var("device", "SL-GW-0217")
            .var("switch", 3)
            .idempotency_key("fault-SL-GW-0217-3"),
    )
    .await?;
// sent.id, sent.channel ("email"), sent.status ("queued")
```

`cx.notify` returns once Floor has queued the message, not when it's delivered. The other forms:

```rust
// SMS: the number with its country code (+92…, or 0092…).
cx.notify(
    Notification::sms("+923001234567")
        .template("sl_fault_sms")
        .var("device", "SL-GW-0217")
        .var("switch", 3),
)
.await?;

// One-off text, no template.
cx.notify(
    Notification::email("ops@example.com")
        .subject("Gate 3 is open")
        .text("Opened by the guard at 18:02."),
)
.await?;

// Push to every device a person registered; data goes to the app.
cx.notify(
    Notification::push("user:42")
        .subject("Fault at SL-GW-0217")
        .text("Switch 3 is not responding")
        .data(serde_json::json!({ "screen": "fault", "device": "SL-GW-0217" })),
)
.await?;
```

| Builder | |
|---|---|
| `Notification::email(to)`, `::sms(to)`, `::push(to)` | the channel and recipient |
| `.template(name)`, `.var(name, value)` | a template and its variables |
| `.lang("en" \| "ur")` | the version; English by default, else the template's only one |
| `.subject(s)`, `.text(s)`, `.html(s)` | a message without a template |
| `.from(address)` | email only: the From address, instead of the provider's |
| `.data(json)` | push only: JSON for the app |
| `.idempotency_key(k)` | sending the same key again returns the first message and sends nothing new |

**Idempotency.** Triggers are delivered at least once, so a handler can run twice for one fault. Give each message a key made from what it's about (`fault-SL-GW-0217-3`): the same key within 30 days returns the first message instead of sending another.

**When Floor refuses.** An unknown template, a missing required variable, an SMS for a project with no SMS provider, a project past its built-in email allowance, a phone number without its country code, or a person with no push device: nothing is queued, and `cx.notify` returns an error. Returned from a route with `?`, it answers 502.

## 4. Follow what happened

```bash
floor messages list --project sl --status failed
floor messages show <id>             # its timeline, the provider and the bodies
floor messages retry <id>            # a failed one, with fresh attempts
```

In the console: **Messages › Message log**, filtered by status, with each message's timeline, the provider it went through, and a retry button.

Statuses only move forward: `queued` → `sent` (the provider took it), or `failed`. Push goes on to `delivered` when Apple or Google took it from Expo.

- **Retries.** When a provider can't be reached or says it's busy, Floor tries the backup at once, then both again after 1 min, 5 min, 15 min, 1 h and 3 h; after that the message fails. A refusal that won't change (a bad address, a number that can't get SMS) fails at once. Keys the provider rejects count as a problem to retry, so fixing them in time lets the message go.
- **Suppressions.** When an email bounces because the address doesn't exist, the address goes on the suppression list and later mail to it fails without being sent. `floor email suppressions` lists them; `floor email unsuppress <address>` lifts one.
- **Push devices.** When Expo, Firebase or Apple says the app is gone from a device, Floor stops sending to it until the app registers again.

Each change is also posted to the project's webhooks as `message.status`.

## Push: register devices

The app gets its device's push token and the product registers it with Floor for the signed-in person: an Expo token (`Notifications.getExpoPushTokenAsync()`), a Firebase registration token, or an iOS device token for Apple. Expo tokens work without a provider of the project's own, through Floor's Expo access; Firebase and Apple tokens need the project's `fcm` or `apns` provider. `Cx` has no call for this yet, so register tokens with Floor's HTTP API and a service client's token ([Sign-in](/docs/services/sign-in#service-clients)):

```http
PUT /v1/projects/sl/push/tokens
{ "token": "ExponentPushToken[xxxxxxxxxxxxxxxxxxxxxx]", "user": "42",
  "platform": "android", "device": "Pixel 8" }
```

- **`kind`** is `expo`, `fcm` or `apns`. Floor tells Expo tokens by their shape; give `kind` for the other two.
- **`user`** is the product's own id for the person; one person can have several devices. Send to all of them with `to: "user:42"`.
- **On sign-out,** remove the device: `DELETE /v1/projects/sl/push/tokens/<token>`.
- **Size.** Title, text and data together are at most about 4 KB.

`floor push tokens sl --user 42` lists a person's devices.

## Testing

`floor::testing::TestApp`'s fake Floor takes every `notify` call and records it; `t.sent()` returns them. See [Testing](/docs/build/testing).
