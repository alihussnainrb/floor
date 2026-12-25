---
title: "ESP32: ESP-IDF and Arduino"
description: "Connect an ESP32 to Floor with ESP-IDF or the Arduino core: claim, MQTT over TLS, readings that survive an outage, settings, commands and release offers."
---

The [C SDK](/docs/services/device-sdk-c) comes ready for the ESP32: the network, the device key and the clock are written for you. Use the ESP-IDF port in an ESP-IDF project, or the `FloorDevice` library in an Arduino sketch.

Both are on [GitHub Releases](https://github.com/alihussnainrb/floor/releases/tag/device-sdk-v0.4.0), as zips. They aren't in the ESP Component Registry or the Arduino Library Manager yet. They're built for ESP-IDF 5 and the Arduino core 3.x, for the ESP32, S3 and C3.

## Before you start

- **A claim code** from **Fleet › Provisioning**, or none, to let the device in by hand ([Devices and MQTT](/docs/services/devices-and-mqtt)).
- **Your project's address.** Copy it from the project's settings in the console. The examples use `https://sl.floor.example`, with its broker at `mqtts://sl.floor.example:8883`. If you run Floor yourself, use its public URL. Where the network only lets HTTPS out, use `wss://sl.floor.example/mqtt` for the broker.

## ESP-IDF

The quickest start is the example, a whole device with Wi-Fi, a reading every few seconds, settings and commands:

```bash
V=0.4.0
curl -fsSLO "https://github.com/alihussnainrb/floor/releases/download/device-sdk-v$V/floor-esp-idf-example-$V.zip"
unzip floor-esp-idf-example-$V.zip && cd floor-esp-idf-example
idf.py set-target esp32s3
idf.py menuconfig          # "Floor example": Wi-Fi, project, claim code
idf.py build flash monitor
```

In your own project, unzip `floor-device-c-0.4.0.zip` from the same release into `components/` and add `floor_device` to your main component's `PRIV_REQUIRES`. Then, once Wi-Fi is up:

```c
#include "floor_esp.h"

static floor_esp_t esp;
static floor_mbedtls_key_t key;
static floor_device_t dev;
static char outbox[8192];                            /* readings wait here until Floor has them */

void floor_task(void *arg)
{
    /* nvs_flash_init() has run. The key is made on first boot and kept in NVS. */
    ESP_ERROR_CHECK(floor_esp_key_load_or_create(&key, NULL) == FLOOR_OK ? ESP_OK : ESP_FAIL);
    floor_esp_time_sync("pool.ntp.org", 30000);      /* Floor checks the device's clock */

    floor_options_t o = {
        .url = "https://sl.floor.example",
        .project = "sl",
        .hardware_id = "SL-SN-0142",
        .claim_code = "K4M7-77Q2-X9AB",
        .kind = "sl-sensor",
        .firmware_version = "1.0.0",
        .on_command = on_command,                    /* as in the C SDK's page */
        .on_config = on_config,
    };
    o.signer = floor_mbedtls_signer(&key);
    ESP_ERROR_CHECK(floor_esp_init(&esp, &o, "mqtts://sl.floor.example:8883") == FLOOR_OK ? ESP_OK : ESP_FAIL);
    floor_init(&dev, &o);
    floor_outbox_init(&dev, outbox, sizeof outbox);

    int64_t next_try = 0, next_reading = 0;
    for (;;) {
        int64_t now = floor_esp_uptime_ms(NULL);
        if (!dev.connected && now >= next_try &&
            ((dev.status == FLOOR_UNCLAIMED && floor_claim(&dev) != FLOOR_OK) ||
             floor_connect(&dev) != FLOOR_OK))
            next_try = now + floor_retry_delay_ms(&dev);
        if (now >= next_reading) {                   /* online or not */
            char r[48];
            snprintf(r, sizeof r, "{\"temp_c\":%.1f}", read_temp());
            floor_publish_telemetry(&dev, r);
            next_reading = now + 10000;
        }
        int was = dev.connected;
        floor_esp_poll(&esp, &dev, 1000);            /* messages, drops, the outbox, the token */
        if (was && !dev.connected)
            next_try = floor_esp_uptime_ms(NULL) + floor_retry_delay_ms(&dev);
    }
}
```

Keep every SDK call in this one task. esp-mqtt runs its own, and `floor_esp_poll` hands over what it heard. Give the task a stack of 10 KB, as the example does.

## Arduino

Download `FloorDevice-0.4.0.zip` from [the release](https://github.com/alihussnainrb/floor/releases/tag/device-sdk-v0.4.0) and install it with **Sketch › Include Library › Add .ZIP Library**. Then:

```cpp
#include <WiFi.h>
#include <FloorDevice.h>

// Your project's address: copy it from the console.
FloorDevice device("https://sl.floor.example", "mqtts://sl.floor.example:8883", "sl");

void setup() {
  Serial.begin(115200);
  WiFi.begin("your-network", "your-password");
  while (WiFi.status() != WL_CONNECTED) delay(250);

  device.claimCode("K4M7-77Q2-X9AB").kind("sl-sensor").firmwareVersion("1.0.0");
  device.onCommand([](FloorCommand &cmd) {
    if (cmd.is("ping")) cmd.ack("\"pong\"");
    else cmd.fail("unknown command");
  });
  if (!device.begin()) Serial.println(device.lastErrorText());   // key, clock, claim
}

void loop() {
  static uint32_t last = 0;
  device.loop();                              // connects, hears Floor, sends what waits
  if (millis() - last >= 10000) {
    last = millis();
    char r[48];
    snprintf(r, sizeof r, "{\"temp_c\":%.1f}", temperatureRead());
    device.telemetry(r);                      // kept until Floor has it
  }
  delay(10);
}
```

- **The hardware ID** is `ESP32-` and the Wi-Fi MAC address unless you give one as the constructor's fourth argument.
- **`onSettings`** gets the desired settings: read them with `get`, apply them, then call `reportApplied()`.
- **`onRelease`** gets a release offer. Downloading and installing it is up to your sketch.
- **`health`** publishes signal strength, uptime and free memory for the console.

The **Sensor** example in the library shows settings, health and a command that switches the LED.

## Readings survive an outage

Every reading is stamped with the time it was taken and waits in the outbox until Floor has stored it. After an outage the backlog goes in batches. Full, the oldest reading goes first.

- **Size:** on ESP-IDF it's the buffer you give `floor_outbox_init`; 8 KB holds about 150 short readings. In Arduino it's 4 KB unless you change it with `outbox(bytes)`.
- **Deep sleep:** put the outbox in memory that survives it, and the readings do too.

```cpp
RTC_DATA_ATTR static char box[4096];
device.outbox(box, sizeof box);
```

A power cut empties it.

## The device key lives in NVS

The key is made on first boot. Floor knows the device by it and doesn't let the same hardware ID in with another one. So **don't erase NVS** when `nvs_flash_init` returns an error, as many examples do. In Arduino, `begin()` returns false and leaves NVS alone.

For a factory reset, call `floor_esp_key_erase(NULL)` or `device.resetKey()`, and revoke the device in Floor so it can claim again with its new key.
