Floor Connect now runs single commands as well as shells, so the CLI's `floor connect … -- <command>` and your AI tools can work on a Linux device. There's also a ready program, floor-agent, for Linux devices without code of your own.

| For | Get |
|---|---|
| A Linux device without a program of its own (PC, Raspberry Pi, Jetson) | `floor-agent-0.3.0-linux-x86_64.tar.gz`, or `-aarch64` for ARM64. [How to install it](https://usefloor.dev/docs/services/floor-connect) |
| Your own program on Linux | In `Cargo.toml`: `usefloor-device = { git = "https://github.com/alihussnainrb/floor", tag = "device-sdk-v0.3.0" }`, with `features = ["connect"]` for Floor Connect |
| ESP32 with ESP-IDF 5.1 or later | `floor-esp-idf-example-0.3.0.zip`, a whole project. For your own project, unzip `floor-device-c-0.3.0.zip` into `components/` and add `floor_device` to `PRIV_REQUIRES` |
| ESP32 with the Arduino core 3.x | `FloorDevice-0.3.0.zip`: *Sketch › Include Library › Add .ZIP Library* |
| Any other C99 firmware | `floor-device-c-0.3.0.zip`, with CMake or your own build |

**What changed**

- **Rust:** a `ConnectPolicy` answers commands too. They run as the same user, and one that runs out of time ends with everything it started. Your code doesn't change, but `max_sessions` now counts commands as well as shells.
- **Rust:** HTTPS goes by the public web's certificates built into the program, as MQTT did already, not by the device's own store. A device with an old store or none connects now. If your Floor's certificate comes from a CA of your own, give it with `Config::root_certificate`.
- **C:** Floor Connect rings can have the kind `command`. If you set `on_connect_ring`, answer only the kinds you know. The code of the C and Arduino SDKs is otherwise the same as 0.2.0.

**What it was tested on.** The Rust SDK and floor-agent were run from end to end against Floor on x86-64 Linux (Ubuntu 24.04) and on ARM64 Linux in an emulator (Debian 12). None of the SDKs has been tried on a real Raspberry Pi, Jetson or ESP32 yet, nor on Windows or macOS. The ESP-IDF code has only been compiled for the ESP32, S3 and C3, and the Arduino library only through ESP-IDF.
