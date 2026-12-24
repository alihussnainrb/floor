# Floor Device for Arduino (ESP32)

Floor's C device SDK wrapped for the ESP32 Arduino core 3.x: claim, the hourly device token,
MQTT over TLS, telemetry with an offline outbox, settings, commands and release offers. See
[examples/Sensor](examples/Sensor/Sensor.ino) and the comments in
[src/FloorDevice.h](src/FloorDevice.h).

- **Boards:** ESP32, -S2, -S3, -C3, -C6 with the Arduino core 3.x (ESP-IDF 5). It uses
  esp-mqtt, esp_http_client and the certificate bundle from the core, and keeps the device key
  in NVS.
- **Offline:** every reading waits in a 4 KB outbox (`outbox(bytes)` to change it), with the
  time it was taken, until Floor has it, and goes in batches after an outage. Full, the oldest
  go first. `outbox(memory, bytes)` with `RTC_DATA_ATTR` memory keeps them through deep sleep.
- **The device key is in NVS.** `begin()` returns false with `lastError()` when NVS can't be
  read; it never erases it, because Floor doesn't let the same hardware ID in with a new key.
- **Fleets:** reconnects and token renewals are spread with jitter, so a fleet doesn't come
  back at once after Floor restarts.

## Install

Get `FloorDevice-<version>.zip` from [the releases](https://github.com/alihussnainrb/floor/releases), then in the Arduino IDE
*Sketch › Include Library › Add .ZIP Library*. It isn't in the Library Manager yet.

## From this repository

The library's `src/` needs Floor's C SDK copied in:

```sh
sdk-arduino/tools/vendor.sh                 # copies sdk-c into sdk-arduino/src
sdk-arduino/tools/vendor.sh --zip dist/     # and makes FloorDevice-<version>.zip
```

Install the zip as above, or link `sdk-arduino` into your `libraries/` folder after vendoring.
