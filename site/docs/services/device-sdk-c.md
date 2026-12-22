---
title: "Device SDK for C"
description: "Put Floor's device protocol on a microcontroller: claim, the hourly token, telemetry, settings, commands and firmware updates, in C99 with no allocation."
---

The C SDK speaks the device side of Floor for firmware: it makes the claim, signs the token request, keeps the token fresh, builds every topic and message, and reads what Floor sends. It's plain C99 and allocates nothing. One device is a single struct of about 7 KB, which you keep static.

It does no networking itself. You hand it a small transport written on top of what your platform has: `esp_http_client` and esp-mqtt on an ESP32, Zephyr's HTTP and MQTT clients, lwIP, paho or libmosquitto on Linux. So the same code runs on ESP-IDF, Zephyr, other RTOSes or bare metal.

It lives in Floor's repository under [`sdk-c/`](https://github.com/alihussnainrb/floor/tree/main/sdk-c). [Devices and MQTT](/docs/services/devices-and-mqtt) explains the protocol it speaks.

## 1. Add it to your build

The library is three files in `src/` and two headers in `include/floor/`.

- **ESP-IDF:** copy `sdk-c` into your project's `components/` (or add it to `EXTRA_COMPONENT_DIRS`). It builds as a component with the mbedTLS key port.
- **Zephyr or any CMake build:** `add_subdirectory(sdk-c)` and link `floor_device`, or add the three source files to your target. Add `ports/mbedtls/floor_mbedtls.c` for the key.
- **Anything else:** compile `src/floor.c`, `src/floor_json.c` and `src/floor_util.c` with `include/` on the include path.

## 2. Give it a transport, a key and a clock

**The transport** is one HTTP call and four MQTT calls. Each returns 0 on success:

| Function | Does |
|---|---|
| `http_post(ctx, url, body, len, &status, resp, cap)` | POST JSON, fill in the status code and the response body |
| `mqtt_connect(ctx, client_id, username, password)` | Connect with MQTT 3.1.1 and a clean session; return once the CONNACK accepts |
| `mqtt_subscribe(ctx, topic, qos)` | Subscribe; fail if the broker refuses |
| `mqtt_publish(ctx, topic, payload, len, qos, retain)` | Publish |
| `mqtt_disconnect(ctx)` | Disconnect |

Your MQTT client's receive callback hands every message to `floor_handle_message`.

**The key** is the device's P-256 key, made on first boot and kept. A signer gives the SDK its public key and signs a SHA-256 digest:

- `ports/mbedtls`: mbedTLS 3.6 (ESP-IDF 5, Zephyr). Keep the 32-byte private key in NVS or Zephyr's settings.
- `ports/openssl`: a key file only its owner can read, for Linux.
- A secure element or PSA: write the two functions yourself. `sign_digest` returns R and S, 32 bytes each; `floor_der_to_raw` converts a DER signature.

**The clock** is `now()`, in unix seconds. Floor refuses token requests from a clock that's more than a minute off, so sync it with NTP, GPS or an RTC first.

## 3. Claim, connect and report

```c
#include "floor/floor.h"
#include "floor/floor_json.h"
#include "floor_mbedtls.h"

static floor_device_t dev;          /* about 7 KB: static, not on the stack */
static floor_mbedtls_key_t key;

void floor_task(void)
{
    floor_options_t opt = {0};
    opt.url = "https://app.usefloor.dev";
    opt.project = "sl";
    opt.hardware_id = "SL-GW-0142";
    opt.claim_code = "K4M7-77Q2-X9AB";      /* from the label; NULL to wait for approval */
    opt.kind = "sl-gateway";
    opt.firmware_version = "3.0.11";
    opt.transport = my_transport;            /* section 2 */
    opt.signer = floor_mbedtls_signer(&key);
    opt.now = my_unix_time;
    opt.on_command = on_command;
    opt.on_config = on_config;
    opt.on_ota = on_ota;
    floor_init(&dev, &opt);

    /* Once, and again after a factory reset. Claiming again with the same key is harmless. */
    if (floor_claim(&dev) == FLOOR_OK)
        printf("key %s\n", dev.key_fingerprint);   /* for an operator to compare */

    for (;;) {
        int rc = floor_connect(&dev);              /* token, MQTT, subscriptions */
        if (rc == FLOOR_ERR_PENDING) { sleep_s(120); continue; }   /* waiting for approval */
        if (rc != FLOOR_OK) { sleep_s(backoff()); continue; }

        while (dev.connected) {
            char buf[96];
            floor_jw_t w;
            floor_jw_init(&w, buf, sizeof buf);
            floor_jw_double(&w, "temp_c", read_temp());
            floor_jw_int(&w, "lamps_on", lamps_on());
            floor_jw_finish(&w);
            floor_publish_telemetry(&dev, buf);

            floor_tick(&dev);                      /* a new token before the old one ends */
            sleep_s(60);
        }
    }
}
```

- **`floor_connect`** gets a token when there's none or it ends within 5 minutes, then connects and subscribes to `cmd`, `config` and `ota`. Desired settings and any release offer arrive at once, because they're retained.
- **`floor_tick`** gets a new token 5 minutes before the old one ends and connects again with it, since the broker closes a connection when its token ends. Call it every few seconds or minutes.
- **When the connection drops**, call `floor_connection_lost(&dev)` from your client's disconnect callback, then `floor_connect` again with a backoff.
- **Nothing is queued.** `floor_publish` fails with `FLOOR_ERR_STATE` while the device is offline. Keep readings yourself if they must survive an outage.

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

## On ESP-IDF

esp-mqtt and `esp_http_client` cover the transport:

- **`http_post`:** `esp_http_client` with method POST and a `Content-Type: application/json` header, reading the body into `resp`.
- **`mqtt_connect`:** set the URI (`mqtts://<mqtt host>:8883`), username, password and client ID in `esp_mqtt_client_config_t`, start the client, and wait on an event group until `MQTT_EVENT_CONNECTED`. The token changes every hour, so give the client the new password on each `mqtt_connect`. Raise esp-mqtt's buffer sizes to 2 KB or more, because the token alone is about 900 bytes.
- **Messages:** esp-mqtt calls your event handler on its own task. Copy `MQTT_EVENT_DATA` into a queue and call `floor_handle_message` from your Floor task, since the SDK isn't thread-safe.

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

`opt.url` must be Floor's public URL, the one it knows itself by: the device signs its token request for `<url>/v1/devices/token`.

## Buffer sizes

Define these before including `floor.h`, or with `-D`:

| Macro | Default | Holds |
|---|---|---|
| `FLOOR_TOKEN_MAX` | 1536 | The device token |
| `FLOOR_REQ_MAX` | 1024 | Request bodies and published JSON (add your certificate chain's size) |
| `FLOOR_RESP_MAX` | 2048 | Response bodies |
| `FLOOR_OTA_URL_MAX` | 1024 | A release's signed download link |
| `FLOOR_TOPIC_MAX` | 160 | `<project>/<hardware id>/<subtopic>` |

## Try it on Linux

`sdk-c/examples/linux` is a whole device: paho.mqtt.c for MQTT, the POSIX port for HTTPS and a key file. It answers `relay.set` and `ping`, applies `telemetry_interval_s`, and acts out updates.

```bash
sudo apt install libpaho-mqtt-dev libssl-dev cmake
cmake -S sdk-c -B build/sdk-c && cmake --build build/sdk-c
FLOOR_PROJECT=sl FLOOR_HARDWARE_ID=SL-GW-0901 FLOOR_CLAIM_CODE=K4M7-77Q2-X9AB \
  build/sdk-c/examples/linux/floor_device_example
```

Without `libpaho-mqtt-dev`, configure with `-DFLOOR_FETCH_PAHO=ON` to download and build paho with the example. `FLOOR_URL` defaults to a Floor on your machine (`http://127.0.0.1:8080`), and `FLOOR_MQTT` to `tcp://127.0.0.1:1883`; use `ssl://<mqtt host>:8883` for a hosted Floor.

## Tests

- **Unit tests:** `ctest --test-dir build/sdk-c` runs the SDK against a fake transport with a real key. They check what it sends and what it makes of Floor's answers.
- **End to end:** `sdk-c/tests/e2e/run.sh build/sdk-c/floor_e2e`, with `FLOOR_OPERATOR_TOKEN` and `FLOOR_PROJECT` set, runs against a Floor. It claims with a fresh claim code, gets a token, publishes telemetry, takes a command and new settings, and checks what Floor recorded.
