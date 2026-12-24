# MQTT

floord runs its own MQTT broker (the `floor-mqtt` crate), in place of EMQX. Devices sign in
with their Floor device token, and floord sees every message, connect and disconnect in its own
process. There is no `$SYS` topic, REST API or second login to keep in step.

## Connecting

- **MQTT over TLS:** `<mqtt hostname>:8883`. The gateway ends TLS and passes the connection
  on, with the device's address (see [gateway.md](gateway.md)).
- **MQTT over WebSocket:** `wss://<floor hostname>/mqtt`, subprotocol `mqtt`. This is for
  devices that can only reach HTTPS (Smart Access Control's edge agents use it).
- **Plain MQTT:** `[mqtt] listen`, `127.0.0.1:1883` by default. It serves this machine (the
  gateway) and, if you open it, the local network.

The gateway passes on each device's address (`[gateway] mqtt_proxy_protocol`, on by default),
so presence shows it. Turned off, every MQTTS device would appear as `127.0.0.1`.

**Tested with the products' own clients** (2026-11-14), all with real Floor device tokens:
- **Floor's simulator** (rumqttc), on plain MQTT: enrolment, approval, token, access rules,
  health, live config and a command acknowledged in 16 ms.
- **Smart Access Control's `MqttLink`** (paho 1.6.1), over WebSocket:
  - config and commands received;
  - preview frames up to 200 KB;
  - another device's topic denied;
  - its retained last will on a killed container.
- **libmosquitto 2.0** (Smart Traffic System's client library), over TLS through the gateway:
  - retained config on subscribe;
  - health delivered;
  - another device's topics denied;
  - a forged password refused;
  - street-lights' retained will on a kill.

**Signing in:** the username is the token's `mqtt_username` (`<project>:<hardware_id>`), and the
password is the device token itself. The broker checks that:
- Floor signed the token;
- it hasn't expired;
- it is a device token (`token_use`);
- it names this username.

The broker also asks the registry that the device is still active, since a revoked device's
token stays valid until it expires. A connection ends when its token expires, as with EMQX, so
fetch a new token before then. A revoked or deleted device is disconnected at once, and can't
sign in again.

## What a device may do

The token's `acl` claim says what the device may do, in EMQX's JWT format, so tokens didn't
change. Floor's tokens allow `<project>/<hardware_id>/#` and nothing else.

```json
[{ "permission": "allow", "action": "all", "topic": "sl/GW-1/#" }]
```

- **Actions:** `publish`, `subscribe` or `all`. The first rule that applies decides, and
  anything no rule allows is denied.
- **Literal topics:** `eq <topic>` matches only that topic, with `+` and `#` taken as plain
  characters.
- **Qualifiers:** `"retain": true|false` and `"qos": [0, 1]` narrow a publish rule.
- **A subscription** is allowed only when every topic it could match is allowed, so `sl/+/health`
  isn't allowed to `sl/GW-1/#`.
- **When something is refused:** a refused publish is dropped (counted, and acknowledged so the
  device doesn't resend it). A refused subscription gets SUBACK failure (0x80).

## What it supports

| | |
|---|---|
| Protocol | MQTT 3.1.1, which all three products' devices use. MQTT 5 is refused with "unacceptable protocol version". |
| QoS | 0 and 1 to subscribers; a QoS 2 subscription is granted 1. QoS 2 publishes are accepted and delivered once. |
| Retained messages | Kept in Postgres (`mqtt.retained`), so desired config and release offers survive a restart. An empty retained payload clears one. |
| Last will | Published when a connection drops without DISCONNECT. It must be a topic the device may publish to. |
| Sessions | Clean sessions. A persistent one (`clean_session = false`) keeps its subscriptions and up to 1,000 queued QoS 1 messages for 2 hours. |
| Takeover | The same client id signing in again as the same username closes the old connection; presence stays online. Another username with that client id is a different session, so no device can take over or resume another's. |
| Keep-alive | A client silent for 1.5 × its keep-alive is disconnected. One in the middle of a big message isn't silent. |

**Limits** (`[mqtt]`):
- `max_connections`: 10,000.
- **Per device:** 20 connections and 20 sessions for one username at once. Its own client id
  again is a takeover, not one more.
- `max_packet_bytes`: 256 KiB. That allows Smart Access Control's preview frames, up to 200 KB.
- `publish_rate`: 50 messages a second per client, with bursts of 4× that. Past it floord reads
  the client's connection no faster than that, so a QoS 1 or 2 sender slows down and loses nothing
  (`floor_mqtt_slowed_total`). QoS 0 messages are dropped and counted.
- 100 subscriptions per client, and up to 100 filters in one SUBSCRIBE.
- **Retained messages:** 100,000 and 64 MiB in all, 40,000 and 24 MiB per project, and 100 per
  username. A client's message past that is delivered and not kept; a backend's `mqtt_publish` is
  refused with an error. floord's own (desired config, release offers) are always kept, and count
  towards the project's.
- **Reconnect throttling:** a client (username and client id) that connects more than 15 times in
  a row is let in once every 4 s. It's slowed down and never locked out, so a device with a bad
  link is back as soon as its link is. Past two or three connections waiting at once, more are
  refused. Only sign-ins that succeed count, so nobody can slow a device down by connecting as it.
- **A token about to end:** a client that connects a fourth time in a row with a token that has
  under 15 minutes left is refused as not authorized, so that it gets a new one. Device SDKs up to
  0.3 need this: when their token was due for renewal they connected again with the old one, about
  once a second. (The throttle then refused them for 5 minutes, every hour.)
- **Failed sign-ins:** more than 30 a minute as one username from one address are refused for 5
  minutes, and more than 600 from one address whoever as. The devices of a site share an address:
  one with a bad token mustn't take the others down.
- **Slow clients:** TLS and a CONNECT get 30 s each (a CONNECT is 64 KiB at most, its will
  included). A client that takes over 30 s to read what it's sent is disconnected.
- **Waiting messages:** up to 1,000 and 16 MiB per client, online or offline; past that the
  oldest go first (counted as dropped).
- **Packet ids** never reuse one still waiting for its acknowledgement.

**By design:**
- **An acknowledgment means floord has the message**, but for two kinds it won't take: one on a
  topic the client may not use, and one past a billing limit. 3.1.1 has no way to say no, and
  unacknowledged they would only come back. Being too fast isn't one of them: such a client waits.
- **A device that's too fast shows it.** The broker tells floord at most every 5 seconds for a
  connection (`Hooks::too_fast`), and the device keeps `slowed_at`, `dropped_at` and
  `dropped_messages`. Its page says so for a day after.
- **Resending happens on reconnect.** Unacknowledged messages are resent then, as 3.1.1 says
  (§4.4), not again within the same connection.

**Not supported**, since no Floor device uses them:
- shared subscriptions (`$share/…`);
- MQTT 5 properties;
- `$SYS` topics.

## Configuration

```toml
[mqtt]
listen = "127.0.0.1:1883"     # unset: no plain listener (WebSocket and MQTTS still work)
max_connections = 10000
max_packet_bytes = 262144
publish_rate = 50
```

The gateway's `mqtt_upstream` points at `listen`. A PROXY v2 header carrying the device's address
is believed only from this machine, and only while the gateway's `mqtt_proxy_protocol` is on.
Off, no local client can claim another address.

**On shutdown** floord closes every connection (sessions keep what wasn't acknowledged, and
wills are published), then waits up to 5 s for retained changes to reach Postgres.

**Sign-in** checks the token against Floor's signing keys, which floord keeps in memory once
read, and asks the registry that the device is still active.

## Watching it

Metrics, on floord's metrics port:
- `floor_mqtt_connections`;
- `floor_mqtt_messages_in_total`;
- `floor_mqtt_dropped_total`;
- `floor_mqtt_slowed_total`;
- `floor_mqtt_denied_total`;
- `floor_mqtt_auth_failures_total`.

The console's Metrics tab charts the messages. `floor realtime status` shows the bridge, and
device presence is in the console and `GET /v1/admin/devices/{id}`.

## Memory

The broker lives inside floord. Measured on 2026-11-14:
- **Idle:** floord used 53 MB in all, at 0.9 % of one core.
- **Under load:** with 300 clients publishing 150 messages a second, it used 58 MB at 3.6 %,
  and dropped nothing.

EMQX alone used 287 MB idle.
