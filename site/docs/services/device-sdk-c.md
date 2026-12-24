---
title: "Device SDK for C"
description: "Put Floor's device protocol on a microcontroller: claim, the hourly token, readings that survive an outage, settings, commands and firmware updates, in C99 with no allocation."
---

The C SDK speaks the device side of Floor for firmware: it makes the claim, signs the token request, keeps the token fresh, keeps readings until Floor has stored them, builds every topic and message, and reads what Floor sends. It's plain C99 and allocates nothing. One device is a single struct of about 7 KB, which you keep static.

**On an ESP32,** start with [ESP32: ESP-IDF and Arduino](/docs/services/device-sdk-esp32): the network, key and clock are written for you there.

The SDK does no networking itself. You hand it a small transport written on top of what your platform has: Zephyr's HTTP and MQTT clients, lwIP, paho or libmosquitto on Linux. So the same code runs on ESP-IDF, Zephyr, other RTOSes or bare metal.

It lives in Floor's repository under [`sdk-c/`](https://github.com/alihussnainrb/floor/tree/main/sdk-c). [Devices and MQTT](/docs/services/devices-and-mqtt) explains the protocol it speaks.

## 1. Add it to your build

The library is three files in `src/` and two headers in `include/floor/`.

- **ESP-IDF:** add the folder to `EXTRA_COMPONENT_DIRS`. It builds as a component with the ESP-IDF port ([ESP32](/docs/services/device-sdk-esp32)).
- **Zephyr or any CMake build:** `add_subdirectory(sdk-c)` and link `floor_device`, or add the three source files to your target. Add `ports/mbedtls/floor_mbedtls.c` for the key.
- **Anything else:** compile `src/floor.c`, `src/floor_json.c` and `src/floor_util.c` with `include/` on the include path.

## 2. Give it a transport, a key and a clock

**The transport** is one HTTP call and four MQTT calls, and two more to send readings without waiting. The first five return 0 on success:

| Function | Does |
|---|---|
| `http_post(ctx, url, body, len, &status, resp, cap)` | POST JSON, fill in the status code and the response body |
| `mqtt_connect(ctx, client_id, username, password)` | Connect with MQTT 3.1.1 and a clean session; return once the CONNACK accepts |
| `mqtt_subscribe(ctx, topic, qos)` | Subscribe; fail if the broker refuses |
| `mqtt_publish(ctx, topic, payload, len, qos, retain)` | Publish; at QoS 1 return once the broker acknowledged it |
| `mqtt_disconnect(ctx)` | Disconnect |
| `mqtt_send(ctx, topic, payload, len)` | Optional: hand over a QoS 1 publish and return its ID, without waiting |
| `mqtt_acked(ctx, id)` | Optional: 1 once the broker acknowledged that ID, 0 while it hasn't, -1 when your client gave up on it |

Your MQTT client's receive callback hands every message to `floor_handle_message`. Log what it returns when that isn't `FLOOR_OK`: the message wasn't in Floor's format (`FLOOR_ERR_PROTOCOL`) or didn't fit (`FLOOR_ERR_TOO_BIG`), and was dropped. [Moving a device that has its own MQTT code](/docs/services/move-a-device) has the formats.

**The key** is the device's P-256 key, made on first boot and kept. A signer gives the SDK its public key and signs a SHA-256 digest:

- `ports/mbedtls`: mbedTLS 3.6 (ESP-IDF 5, Zephyr). Keep the 32-byte private key in NVS or Zephyr's settings.
- `ports/openssl`: a key file only its owner can read, for Linux.
- A secure element or PSA: write the two functions yourself. `sign_digest` returns R and S, 32 bytes each; `floor_der_to_raw` converts a DER signature.

**The clock** is `now()`, in unix seconds. Floor refuses token requests from a clock that's more than a minute off, so sync it with NTP, GPS or an RTC first. Give `now_ms()` (unix milliseconds) and `uptime_ms()` (milliseconds since power-on) too if you have them: readings taken before the clock is set then get their right time once it is.

## 3. Claim, connect and report

```c
#include "floor/floor.h"
#include "floor/floor_json.h"
#include "floor_mbedtls.h"

static floor_device_t dev;          /* about 7 KB: static, not on the stack */
static floor_mbedtls_key_t key;
static char outbox[8192];           /* readings wait here until Floor has them */

void floor_task(void)
{
    floor_options_t opt = {0};
    opt.url = "https://sl.floor.example"; /* your project's address, from the console */
    opt.project = "sl";
    opt.hardware_id = "SL-GW-0142";
    opt.claim_code = "K4M7-77Q2-X9AB";      /* from the label; NULL to wait for approval */
    opt.kind = "sl-gateway";
    opt.firmware_version = "3.0.11";
    opt.transport = my_transport;            /* section 2 */
    opt.signer = floor_mbedtls_signer(&key);
    opt.now = my_unix_time;
    opt.now_ms = my_unix_time_ms;
    opt.uptime_ms = my_uptime_ms;
    opt.on_command = on_command;
    opt.on_config = on_config;
    opt.on_ota = on_ota;
    floor_init(&dev, &opt);
    floor_outbox_init(&dev, outbox, sizeof outbox);

    int64_t next_try = 0, next_reading = 0;
    for (;;) {
        int64_t now = my_uptime_ms(NULL);
        if (!dev.connected && now >= next_try) {
            /* Claim once (again is harmless), then token, MQTT and subscriptions. */
            if ((dev.status == FLOOR_UNCLAIMED && floor_claim(&dev) != FLOOR_OK) ||
                floor_connect(&dev) != FLOOR_OK)
                next_try = now + floor_retry_delay_ms(&dev);
        }
        if (now >= next_reading) {                 /* online or not */
            char buf[96];
            floor_jw_t w;
            floor_jw_init(&w, buf, sizeof buf);
            floor_jw_double(&w, "temp_c", read_temp());
            floor_jw_int(&w, "lamps_on", lamps_on());
            floor_jw_finish(&w);
            floor_publish_telemetry(&dev, buf);
            next_reading = now + 60000;
        }
        floor_tick(&dev);                          /* sends what waits, renews the token */
        sleep_ms(200);
    }
}
```

- **`floor_connect`** gets a token when there's none or it ends within 5 minutes, then connects and subscribes to `cmd`, `config` and `ota`. Desired settings and any release offer arrive at once, because they're retained. While the device waits for approval it returns `FLOOR_ERR_PENDING`.
- **`floor_tick`** sends what waits in the outbox. It also gets a new token 5 to 15 minutes before the old one ends and connects again with it, since the broker closes a connection when its token ends. Call it a few times a second.
- **When the connection drops**, call `floor_connection_lost(&dev)` from your client's disconnect callback, and set `next_try` as above. `floor_retry_delay_ms` backs off from 1 to 60 seconds at random moments, so a fleet doesn't come back at once.
- **`dev.key_fingerprint`** is filled in by the claim. Print it for an operator to compare.

### Readings survive an outage

With an outbox, `floor_publish_telemetry` stamps each reading with the time it was taken and keeps it until Floor has stored it. That goes for readings taken online too, because a connection that just died can look alive for a minute. After an outage the backlog goes in batches, and Floor files each reading at its own time.

- **Size:** 4 to 16 KB is typical. 8 KB holds about 150 short readings. Full, the oldest goes first. Readings over 6 days old are dropped, because Floor files a reading at its own time only up to 7 days back.
- **Resets and deep sleep:** put the buffer in memory that survives them, and `floor_outbox_init` keeps what's in it.
- **`floor_outbox_stats(&dev)`** says how many readings wait, were sent and were dropped.
- **Without `mqtt_send` and `mqtt_acked`** readings go through `mqtt_publish`, and your loop waits for each acknowledgment. Floor acknowledges once it has stored the readings, which can take a while when its database restarts.

Without `floor_outbox_init` nothing is kept: readings go out at QoS 0 and fail with `FLOOR_ERR_STATE` offline, as health and other messages do.

## 4. Commands, settings and updates

```c
static void on_command(floor_device_t *d, const floor_command_t *cmd, void *user)
{
    floor_json_value_t v;
    int64_t sw;
    if (strcmp(cmd->name, "relay.set") == 0 &&
        floor_json_find(cmd->args, cmd->args_len, "switch", &v) == 1 &&
        floor_json_int(&v, &sw) == 0) {
        set_relay((int)sw);
        floor_ack_command(d, cmd->id, "{\"state\":\"on\"}");
    } else {
        floor_fail_command(d, cmd->id, "unknown command");
    }
}

static void on_config(floor_device_t *d, const floor_desired_t *desired, void *user)
{
    /* desired->config is the settings object, raw JSON: read what you know, apply it, */
    /* and report what now runs (retained on <device>/state). */
    apply_settings(desired->config, desired->config_len);
    floor_report_state(d, desired->version, running_settings_json());
}

static void on_ota(floor_device_t *d, const floor_ota_offer_t *offer, void *user)
{
    if (!offer) return;                         /* withdrawn or cleared */
    floor_report_ota(d, offer->release, "downloading", 0, NULL, NULL);
    /* Download offer->url, check offer->sha256 with floor_sha256_*, verify offer->signature
       with the release key built into the firmware, write the spare partition. */
    floor_report_ota(d, offer->release, "installing", -1, NULL, NULL);
    /* ...after the new image has booted: */
    floor_report_ota(d, offer->release, "installed", -1, offer->version, NULL);
}
```

- **Commands** past their `expires_at` are dropped before `on_command` sees them, because Floor has already marked them timed out. Answer within the command's timeout (30 seconds by default).
- **`cmd->args` and `desired->config`** point into the MQTT payload. Read them with `floor_json_find` and the `floor_json_*` readers, and copy anything you keep.
- **The offer** is retained, so it comes again after every reconnect until you report `installed` or `failed`. Keep the release ID if your update outlives a connection.

[Releases](https://github.com/alihussnainrb/floor/blob/main/docs/releases.md) has the rollout side: rings, automatic pauses, what each report does.

## A shell from Floor

On a device that can run one, set `on_connect_ring`. The SDK calls it when a person on your team asks for a shell (**Connect** on the device's page). The SDK has checked that the ring comes from the device's own Floor and hasn't expired. Your code opens the WebSocket and pipes a terminal through it; [Devices](https://github.com/alihussnainrb/floor/blob/main/docs/devices.md#floor-connect-a-shell-on-a-linux-device) has the messages.

Look at `ring->kind` first and answer only what your code can do. `shell` is a terminal. `command` runs one command: `floor connect … -- <command>`, and everything AI tools do except shells. Don't answer a kind you don't know: Floor tells whoever asked that the device didn't answer. Leave `on_connect_ring` unset and the device never hears a ring.

The [Rust SDK](/docs/services/device-sdk-rust) has both, and so does the ready program [floor-agent](/docs/services/floor-connect).

## Errors

Every call returns `FLOOR_OK` (0) or a negative code; `floor_strerror` names it.

| Code | Means |
|---|---|
| `FLOOR_ERR_PENDING` | Waiting for approval. Ask again every few minutes |
| `FLOOR_ERR_REVOKED` | Revoked. No tokens until it claims again |
| `FLOOR_ERR_REFUSED` | The project rejected this key or certificate (claim 403) |
| `FLOOR_ERR_CONFLICT` | The hardware ID is registered with another key (claim 409) |
| `FLOOR_ERR_UNAUTHORIZED` | The assertion was refused: check the clock and `opt.url` |
| `FLOOR_ERR_TRANSPORT` | Your HTTP or MQTT call failed |
| `FLOOR_ERR_HTTP` | Another HTTP status, in `dev.http_status` |
| `FLOOR_ERR_TOO_BIG` | A buffer was too small: raise the matching `FLOOR_*_MAX` |
| `FLOOR_ERR_STATE` | Not connected yet, or no token |

`opt.url` must be your project's address (copy it from the project's settings in the console), or the public URL of a Floor you run yourself: the device signs its token request for `<url>/v1/devices/token`, so an IP address or another name is refused.

## Buffer sizes

Define these before including `floor.h`, or with `-D`:

| Macro | Default | Holds |
|---|---|---|
| `FLOOR_TOKEN_MAX` | 1536 | The device token |
| `FLOOR_REQ_MAX` | 1024 | Request bodies and published JSON (add your certificate chain's size) |
| `FLOOR_RESP_MAX` | 2048 | Response bodies |
| `FLOOR_OTA_URL_MAX` | 1024 | A release's signed download link |
| `FLOOR_TOPIC_MAX` | 160 | `<project>/<hardware id>/<subtopic>` |
| `FLOOR_BATCH_BYTES` | 8192 | One batch of readings from the outbox: keep it under your MQTT client's buffer |

## Try it on Linux

`sdk-c/examples/linux` is a whole device: paho.mqtt.c for MQTT, the POSIX port for HTTPS and a key file. It answers `relay.set` and `ping`, applies `telemetry_interval_s`, and acts out updates.

```bash
sudo apt install libpaho-mqtt-dev libssl-dev cmake
cmake -S sdk-c -B build/sdk-c && cmake --build build/sdk-c
FLOOR_PROJECT=sl FLOOR_HARDWARE_ID=SL-GW-0901 FLOOR_CLAIM_CODE=K4M7-77Q2-X9AB \
  build/sdk-c/examples/linux/floor_device_example
```

Its readings wait in a file, so they survive a restart; `FLOOR_OUTBOX` says where.

Without `libpaho-mqtt-dev`, configure with `-DFLOOR_FETCH_PAHO=ON` to download and build paho with the example. `FLOOR_URL` defaults to a Floor on your machine (`http://127.0.0.1:8080`), and `FLOOR_MQTT` to `tcp://127.0.0.1:1883`; use `ssl://<your project's address>:8883` on Floor's hosted service.

## Tests

- **Unit tests:** `ctest --test-dir build/sdk-c` runs the SDK against a fake transport with a real key. They check what it sends and what it makes of Floor's answers.
- **End to end:** `sdk-c/tests/e2e/run.sh build/sdk-c/floor_e2e`, with `FLOOR_OPERATOR_TOKEN` and `FLOOR_PROJECT` set, runs against a Floor. It claims with a fresh claim code, gets a token, publishes telemetry, takes a command and new settings, and checks what Floor recorded.
