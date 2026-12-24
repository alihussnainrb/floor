---
title: "Move an existing device to the SDK"
description: "Switch a device that has its own MQTT code to a Floor device SDK: keep its key and hardware id, put its topics where Floor expects them, and send messages in Floor's format."
---

You have a device in the field with its own MQTT code, on Floor or on another broker, and want a [device SDK](/docs/services/device-sdk-rust) to do that part. This page is what to check first, in the order to do it. The examples are in Rust; the [C SDK](/docs/services/device-sdk-c) works the same way.

| | What happens to it |
|---|---|
| The device's key | Keep it, if it's a P-256 key |
| Its hardware id | Keep it |
| Claim, tokens, reconnecting, keeping readings while offline | The SDK does it. Remove yours |
| Topics Floor uses itself, such as `cmd` and `config` | Must carry Floor's format |
| Your own topics | Move them under `app/…` |
| An "online" status you keep yourself | Remove it. Floor knows |

## 1. Keep its key

To Floor, a device is its hardware id and its key. With both unchanged, a device that's already on Floor stays the same device, with its history, settings and organization, and claiming again changes nothing. **With a new key and the same hardware id it's refused** (`Conflict`) until somebody revokes the old one.

The key has to be a P-256 private key (also called `prime256v1` or `secp256r1`). The Rust SDK keeps it in a file as 64 hex characters. This makes that file from a PEM key, `EC PRIVATE KEY` or `PRIVATE KEY`:

```bash
umask 077
openssl pkey -in old-key.pem -noout -text \
  | sed -n '/^priv:/,/^pub:/{/^ /p}' | tr -d ' :\n' > device.key
wc -c device.key      # must say 64
```

Give its path to `DeviceKey::load_or_create`. **Check the path before you ship:** when there's no file there, the SDK makes a new key, and that's a new device to Floor. An update can refuse to go on instead:

```rust
let (key, new) = DeviceKey::load_or_create("/var/lib/floor/device.key")?;
if new {
    return Err("the old key wasn't carried over".into());
}
```

From your own storage, `DeviceKey::from_bytes` takes the 32 bytes of the private key. In C, that's `floor_mbedtls_load`.

A device with another kind of key (RSA, Ed25519, a password) needs a new one. Let the SDK make it.

## 2. Let it in

A device that's already on Floor with this key needs nothing. One that comes from another broker has to be let in once, by one of these:

- **A claim code** for each device, sent along with the update, made with `--auto-approve`. See [Make claim codes](/docs/services/devices-and-mqtt#1-make-claim-codes-for-the-labels).
- **Its factory certificate**, with an enrollment group that trusts your CA.
- **You**, in the console under **Waiting to join**. Compare the fingerprint there with the one of the key you have on record.

## 3. Move its topics

A device may use only the topics under `<project>/<hardware id>/`. The SDK adds that part, so your code names what comes after it.

These belong to Floor. Use them for what they're for, through the SDK's own calls, and nothing else:

| Topic | In the SDK |
|---|---|
| `cmd`, `cmd/ack` | `Event::Command`, `cmd.ack`, `cmd.fail` |
| `config`, `state` | `Event::Config`, `desired.report_applied` |
| `ota`, `ota/status` | `Event::Ota`, `offer.report` |
| `telemetry`, `telemetry/batch` | `telemetry`, `telemetry_batch` |
| `events` | `event` |
| `health` | `health` |
| `connect/…` | [Floor Connect](/docs/services/floor-connect) |

Everything else goes under `app/`. A topic such as `gates/7/display` becomes `app/display`:

```rust
let config = Config::new("https://sac.floor.example", "sac", "GATE-07")
    .subscribe("app/display");                       // arrives as Event::Message

conn.publish("app/lane", b"closed".to_vec(), QoS::AtLeastOnce, false).await?;
```

A message on a topic that isn't the device's own is refused, but still acknowledged, so the device sees no error. If something doesn't arrive, check its topic first.

## 4. Send messages in Floor's format

**Commands.** Send them from your backend with [`cx.command`](/docs/services/devices-and-mqtt#7-send-a-command-and-read-the-answer), not by publishing on `cmd` yourself. Then the format is right, and Floor tracks the answer. If you do publish one, this is the format:

```json
{ "id": "831", "name": "open_barrier", "args": { "lane": 2 }, "sent_at": 1798110000, "expires_at": 1798110030 }
```

- **`id` is text.** `"id": 831` isn't a command to the SDK, and the device never sees it.
- **`expires_at`** is in unix seconds. The SDK drops a command that comes later than that. Without it, a command never expires.

Commands in a format of your own can stay as they are on a topic such as `app/commands`, where the SDK hands you the bytes.

**Settings** on `config` are `{ "version": 14, "config": { … } }`. Floor sends them itself, so don't publish there.

**Readings** are one JSON object each. The SDK adds the time as `ts` unless the reading has its own, in unix seconds, unix milliseconds or RFC 3339.

**When the SDK can't read a message, it drops it and logs a warning** with the topic and the reason. The Rust SDK logs with `tracing`, so set up a subscriber, or you won't see it:

```rust
tracing_subscriber::fmt().init();
```

```text
WARN floor_device::connection: dropped a message that isn't in Floor's format; see https://usefloor.dev/docs/services/move-a-device topic=sac/GATE-07/cmd bytes=37 error=invalid type: integer `831`, expected a string at line 1 column 11
```

In C, `floor_handle_message` returns `FLOOR_ERR_PROTOCOL` for it. The ESP-IDF port logs that for you.

## 5. Remove your own online status

Floor sees each device connect and drop, and tells your backend: [`#[device(online, offline)]`](/docs/services/devices-and-mqtt#6-hear-the-device-in-the-backend), or `online` in `cx.device`. A retained "online" message of your own stays behind when the device loses power, so remove it, together with its last will. The SDK has no setting for a last will.

Clear the old message too, or subscribers go on getting it. Publish an empty one to the same topic, retained:

```rust
conn.publish("status", Vec::new(), QoS::AtLeastOnce, true).await?;
```

## 6. Keep one connection

Take your own MQTT client out in the same update. Two programs signed in as the same device disconnect each other over and over, and Floor then refuses the device for 5 minutes. For the same reason, don't run floor-agent beside it: [allow Floor Connect in your program](/docs/services/floor-connect#in-your-own-program) instead.

Two things may work differently from what you had:

- **Sending fast.** Floor takes 50 messages a second from a device. [Past that](/docs/services/devices-and-mqtt#how-fast-a-device-may-send) it slows the device down.
- **Pictures and other big messages.** `publish` only puts them in a queue. Use [`publish_and_wait`](/docs/services/device-sdk-rust#only-the-newest-on-a-slow-link) so that old ones don't pile up on a slow link.

## 7. Roll it out

1. **Backend first.** Make it understand the old topics and the new ones, so both kinds of device work meanwhile.
2. **One device on your desk.** Run the checks below.
3. **A few in the field, then the rest.** Keep the old version and the old key file on the device, so it can go back.
4. **Clean up** once every device reports the new `firmware_version`: the old topics in the backend, and the old broker.

Check on the first device:

- In the console it's the **same device** as before, not a second one waiting to join, and it's online.
- A command from the device's page is answered.
- A changed setting goes to **In sync**.
- With the network unplugged for a few minutes and back, the readings from that time are there.
- Its log has no warnings about dropped messages, and its page doesn't say that it sends too fast.
