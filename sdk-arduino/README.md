# Floor Device for Arduino (ESP32)

Floor's C device SDK wrapped for the ESP32 Arduino core 3.x: claim, the hourly device token,
MQTT over TLS, telemetry with an offline outbox, settings, commands and release offers. See
[examples/Sensor](examples/Sensor/Sensor.ino) and the comments in
[src/FloorDevice.h](src/FloorDevice.h).

- **Boards:** ESP32, -S2, -S3, -C3, -C6 with the Arduino core 3.x (ESP-IDF 5). It uses
  esp-mqtt, esp_http_client and the certificate bundle from the core, and keeps the device key
  in NVS.
- **Offline:** readings taken while the device is offline wait in a 4 KB outbox
  (`outbox(bytes)` to change it) with the time they were taken, and go to Floor in batches once
  it's back. Full, the oldest go first.
- **Fleets:** reconnects and token renewals are spread with jitter, so a fleet doesn't come
  back at once after Floor restarts.

## From this repository

The library's `src/` needs Floor's C SDK copied in:

```sh
sdk-arduino/tools/vendor.sh                 # copies sdk-c into sdk-arduino/src
sdk-arduino/tools/vendor.sh --zip dist/     # and makes FloorDevice-<version>.zip
```

Install the zip with *Sketch › Include Library › Add .ZIP Library*, or link `sdk-arduino` into
your `libraries/` folder after vendoring.
