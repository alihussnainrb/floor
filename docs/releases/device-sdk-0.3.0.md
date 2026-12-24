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
- **C:** Floor Connect rings can have the kind `command`. If you set `on_connect_ring`, answer only the kinds you know. The code of the C and Arduino SDKs is otherwise the same as 0.2.0.

@@TESTED@@
