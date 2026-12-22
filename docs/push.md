# Messaging: push notifications

Products send push notifications through Floor with the same messages API as email and SMS
([messaging.md](messaging.md)). Each device's token has a kind, and goes through the project's
provider for that kind:

| Kind | Token | Provider |
|---|---|---|
| `expo` | `ExponentPushToken[…]` (or `ExpoPushToken[…]`), from `Notifications.getExpoPushTokenAsync()` | The project's `expo` provider, else Floor's own Expo access (`[notify.push]`) |
| `fcm` | A Firebase registration token | The project's `fcm` provider (a service account's JSON key) |
| `apns` | An iOS device token (64 or more hex characters) | The project's `apns` provider (`.p8` key, team, key id, bundle id, `production` or `sandbox`) |

Push providers have no backup: a project has at most one main provider per kind. The code is
`crates/notify/src/push.rs` (tokens, Expo, receipts) and `drivers.rs` (Firebase and Apple).

## Registering devices

The app gets its push token and gives it to the product's backend, which registers it with
Floor for the signed-in person:

```http
PUT {floor}/v1/projects/sl/push/tokens
{ "token": "ExponentPushToken[xxxxxxxxxxxxxxxxxxxxxx]", "user": "42",
  "platform": "android", "device": "Pixel 8" }
```

- **`kind`**: `expo`, `fcm` or `apns`. Expo tokens are recognised by their shape; Firebase and
  Apple tokens need `kind`. A token that doesn't look like its kind is refused.
- **`user`**: the product's own id for the person. One person can have several devices.
- **`platform`**: `ios`, `android` or `web`.
- **Registering again** refreshes a device (and its kind) and puts it back in use if it had
  been retired.
- **On sign-out**, the backend removes the device:
  `DELETE /v1/projects/sl/push/tokens/<token>`.
- **Listing**: `GET /v1/projects/sl/push/tokens?user=42`, or `floor push tokens sl --user 42`.
- **By hand**: `floor push register sl <token> --user 42 [--kind expo|fcm|apns]`.

## Sending

```http
POST {floor}/v1/projects/sl/messages
{ "channel": "push", "to": "user:42", "subject": "Fault at SL-GW-0217",
  "text": "Switch 3 is not responding", "data": { "screen": "fault", "device": "SL-GW-0217" } }
```

- **`to`**: `user:<id>` sends to all of the person's active devices; a token sends to that one
  device (an Expo token, or a registered Firebase or Apple token).
- **`subject`** is the notification's title, **`text`** its body, and **`data`** a JSON object
  handed to the app. Title, text and data together are at most about 4 KB.
- **Firebase** gets `data` with every value as a string. **Apple** gets `data`'s keys beside
  `aps` (an `aps` key in `data` is dropped), with the default sound.
- **Templates**: a push template (`"channel": "push"`) works too; its subject is the title.
- **Errors**: a person with no active device answers `422` at once.

```bash
floor messages send sl --push --to user:42 --subject "Shift reminder" --text "Your shift starts at 18:00"
```

A worker sends due push messages, 20 at a time. It splits the person's devices by kind: Expo
tokens go in batches of 100 to Expo, Firebase and Apple tokens one at a time to their service.
A kind with no provider (Firebase or Apple tokens without an `fcm` / `apns` provider, or Expo
tokens without an Expo provider or Floor's own access) fails for those devices with a pointer
to Messages › Providers.

### Statuses

- **`sent`**: at least one device's service took it. The log notes "sent to n devices", and
  which failed.
- **`delivered`**:
  - **Firebase and Apple** devices are delivered as soon as Google or Apple accepts them, so a
    message to them goes straight on to `delivered`.
  - **Expo** devices are delivered when Expo's receipt says Apple or Google accepted it. Floor
    reads receipts about 15 minutes after sending, with the access token the ticket was sent
    with.
  - Neither proves the phone showed it; Apple and Google don't report that.
- **`failed`**: no device took it, or every Expo receipt failed.
- **Webhooks**: each change is a `message.status` webhook.
- **Per device**: the message's detail in the console (or `GET /v1/admin/messages/{id}`) lists each
  device with its kind, its own status and the service's error, such as
  `DeviceNotRegistered`, `MessageTooBig`, `UNREGISTERED` or `BadDeviceToken`.

**Retired devices:** when the service says the app is no longer on a device (Expo's
`DeviceNotRegistered`, at sending or in a receipt; Firebase's `UNREGISTERED` or `NOT_FOUND`;
Apple's 410, `BadDeviceToken` or `DeviceTokenNotForTopic`), Floor stops sending to it. It shows
as `off` in the token list until the app registers it again.

**Retries:** when no device took it and some failure could pass (the service unreachable,
429, 5xx, or keys it refused), the message is retried after 1 min, 5 min, 15 min, 1 h and 3 h
(6 attempts). Once any device took it, the rest aren't retried.

## Configuration

Projects add their own `expo`, `fcm` and `apns` providers (Messages › Providers, or
`floor providers add`). An Expo provider's only secret is an `access_token`, needed when the
Expo project has enhanced push security on.

Floor's own Expo access, for projects without an Expo provider:

```toml
[notify.push]
expo_url = "https://exp.host"   # the default
access_token = "…"              # only if the Expo project requires access tokens (env FLOORD_NOTIFY__PUSH__ACCESS_TOKEN)
```

Without `[notify.push]`, Expo tokens need the project's own Expo provider. Expo carries the
Apple and Google credentials of each app (set up with `eas credentials`), so Expo push needs
none of Floor's.

## Not built yet

- **Console screen for devices:** registered devices are listed by the API and CLI only. A
  console screen for them needs a design first.
- **Registering from `Cx`:** backends register tokens over HTTP; `Cx` has no call for it yet.
- **Notification options:** sounds beyond the default, badges, Android channels and scheduled
  sends.
