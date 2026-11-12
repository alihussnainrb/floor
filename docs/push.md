# Messaging: push notifications

Products with an Expo (React Native) app send push notifications through Floor with the same
messages API as email and WhatsApp. Floor sends them through Expo's push service, which hands
them to Apple (APNs) and Google (FCM).

## Registering devices

The app gets its Expo push token (`Notifications.getExpoPushTokenAsync()`) and gives it to the
product's backend, which registers it with Floor for the signed-in person:

```http
PUT {floor}/v1/projects/sl/push/tokens
{ "token": "ExponentPushToken[xxxxxxxxxxxxxxxxxxxxxx]", "user": "42",
  "platform": "android", "device": "Pixel 8" }
```

- **`user`**: the product's own id for the person. One person can have several devices.
- **Registering again** refreshes a device and puts it back in use if it had been retired.
- **On sign-out**, the backend removes the device:
  `DELETE /v1/projects/sl/push/tokens/ExponentPushToken[…]`.
- **Listing**: `GET /v1/projects/sl/push/tokens?user=42`, or `floor push tokens sl --user 42`.

## Sending

```http
POST {floor}/v1/projects/sl/messages
{ "channel": "push", "to": "user:42", "subject": "Fault at SL-GW-0217",
  "text": "Switch 3 is not responding", "data": { "screen": "fault", "device": "SL-GW-0217" } }
```

- **`to`**: `user:<id>` sends to all of the person's active devices; an Expo push token sends
  to that one device.
- **`subject`** is the notification's title, **`text`** its body, and **`data`** a JSON object
  handed to the app. Title, text and data together are at most about 4 KB.
- **Templates**: a push template (`"channel": "push"`) works too; its subject is the title.
- **Errors**: a person with no registered device answers `422` at once.

```bash
floor messages send sl --push --to user:42 --subject "Shift reminder" --text "Your shift starts at 18:00"
```

### Statuses

- **`sent`**: Expo accepted it for at least one device. The log notes "Expo took it for n
  devices".
- **`delivered`**: Apple or Google accepted it from Expo for at least one device. Floor reads
  Expo's receipts about 15 minutes after sending. This doesn't prove the phone showed it, since
  neither Apple nor Google reports that.
- **`failed`**: no device accepted it.
- **Webhooks**: each change is a `message.status` webhook.
- **Per device**: the message's detail in the console (or `GET /v1/messages/{id}`) lists each
  device with its own status and Expo's error, such as `DeviceNotRegistered` or
  `MessageTooBig`.

**Retired devices:** when Expo says an app is no longer on a device (`DeviceNotRegistered`, at
sending or in a receipt), Floor stops sending to that device. It shows as `off` in the token
list until the app registers it again.

**Retries:** Expo being down or rate-limiting is retried after 1 min, 5 min, 15 min, 1 h and 3 h
(6 attempts).

## Configuration

```toml
[notify.push]
expo_url = "https://exp.host"   # the default
access_token = "…"              # only if the Expo project requires access tokens (env FLOORD_NOTIFY__PUSH__ACCESS_TOKEN)
```

Without `[notify.push]`, push is off. Expo carries the Apple and Google credentials of each
app (set up with `eas credentials`), so Floor needs none of its own.

## Not built yet

- **Console screen for devices:** registered devices are listed by the API and CLI only. A
  console screen for them needs a design first.
- **Notification options:** sounds beyond the default, badges, Android channels and scheduled
  sends.
