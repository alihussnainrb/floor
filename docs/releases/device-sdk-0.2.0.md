Floor's device SDKs, first release: claim a device, keep its hourly token fresh, send telemetry over MQTT with an outbox that keeps readings while it's offline, and take commands, settings and updates.

| For | Get |
|---|---|
| Linux devices and gateways (Raspberry Pi, Jetson, industrial PCs) | In `Cargo.toml`: `usefloor-device = { git = "https://github.com/alihussnainrb/floor", tag = "device-sdk-v0.2.0" }` |
| ESP32 with ESP-IDF 5.1 or later | `floor-esp-idf-example-0.2.0.zip`, a whole project. For your own project, unzip `floor-device-c-0.2.0.zip` into `components/` and add `floor_device` to `PRIV_REQUIRES` |
| ESP32 with the Arduino core 3.x | `FloorDevice-0.2.0.zip`: *Sketch › Include Library › Add .ZIP Library* |
| Any other C99 firmware | `floor-device-c-0.2.0.zip`, with CMake or your own build |

**Not tried on real hardware yet.** The Rust and C SDKs are tested end to end against Floor on Linux, with 1,000 simulated devices. The ESP-IDF code has only been compiled for the ESP32, S3 and C3, and the Arduino library only through ESP-IDF.
