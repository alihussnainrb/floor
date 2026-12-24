Devices keep their connection: this version fixes a fault that could take a Linux device offline for five minutes every hour. Floor Connect now also runs single commands and shows a device's screen, live or as a picture. And there's a ready program, floor-agent, for Linux devices without code of your own. This follows 0.2.0; there was no 0.3.0.

| For | Get |
|---|---|
| A Linux device without a program of its own (PC, Raspberry Pi, Jetson) | `floor-agent-0.4.0-linux-x86_64.tar.gz`, or `-aarch64` for ARM64. [How to install it](https://usefloor.dev/docs/services/floor-connect) |
| Your own program on Linux | In `Cargo.toml`: `usefloor-device = { git = "https://github.com/alihussnainrb/floor", tag = "device-sdk-v0.4.0" }`, with `features = ["connect"]` for Floor Connect |
| ESP32 with ESP-IDF 5.1 or later | `floor-esp-idf-example-0.4.0.zip`, a whole project. For your own project, unzip `floor-device-c-0.4.0.zip` into `components/` and add `floor_device` to `PRIV_REQUIRES` |
| ESP32 with the Arduino core 3.x | `FloorDevice-0.4.0.zip`: *Sketch › Include Library › Add .ZIP Library* |
| Any other C99 firmware | `floor-device-c-0.4.0.zip`, with CMake or your own build |

**Connections (Rust and floor-agent). Update for this one**

- **The hourly renewal** is one reconnect. Before, a device could connect again and again with its old sign-in, until Floor refused it for five minutes.
- **If Floor can't be reached for a renewal,** the connection stays and the device tries again.
- **Where port 8883 is closed,** the device goes over WebSocket on port 443 by itself, unless your program set the MQTT address.
- **On a very slow link** it waits up to four times longer before it takes the connection for dead, so big messages get through.
- **A device whose clock is wrong** gets in: it goes by Floor's clock.
- **floor-agent** tries again at least once a minute, and systemd starts it again if it ever hangs.
- **Floor Connect** dials back again when the network fails. A shell that's open still ends when its connection breaks.

**Floor Connect**

- **floor-agent** is new: Floor Connect, health and presence for a Linux device, with one command to install it.
- **Commands (Rust):** a `ConnectPolicy` answers commands as well as shells. They run as the same user, and one that runs out of time ends with everything it started. Your code doesn't change, but `max_sessions` now counts commands too.
- **The screen (floor-agent):** it shows the screen of the user under `[connect]`, on X11 and on Wayland with labwc, sway and others that have wlroots' protocols (Raspberry Pi OS). GNOME and KDE on Wayland can't be shown: use their Xorg session. [What it does and doesn't do](https://usefloor.dev/docs/services/floor-connect#the-screen).
- **The screen is on** where Floor Connect is on, for everyone in your team who can open a shell on the device. Nothing on the device tells the person in front of it that somebody is looking. To keep it private, set `screen = false` under `[connect]` in `/etc/floor/agent.toml`.
- **AI tools** can take a screenshot, only where a team owner has turned on **AI tools can control devices**.
- **The screen (Rust):** `ConnectPolicy::screen` names the command that shows it. Without it your program shows none.

**Messages**

- **Messages that aren't in Floor's format** (a command whose `id` is a number, for example) are logged with their topic and what's wrong, by the Rust SDK and on ESP-IDF and Arduino. They used to disappear without a word. In your own C firmware, log what `floor_handle_message` returns.
- **Waiting for one (Rust):** `Publisher::publish_and_wait` returns once Floor has the message. Use it to send only the newest of something big, such as a camera's preview, on a slow link.
- **Moving a device that already talks MQTT to Floor?** There's now [a guide](https://usefloor.dev/docs/services/move-a-device).

**Also changed**

- **Rust:** HTTPS goes by the public web's certificates built into the program, as MQTT did already, not by the device's own store. If your Floor's certificate comes from a CA of your own, give it with `Config::root_certificate`.
- **C:** Floor Connect rings can have the kind `command`. If you set `on_connect_ring`, answer only the kinds you know. The C and Arduino SDKs never had the renewal fault.

**What it was tested on.** The Rust SDK and floor-agent were run from end to end against Floor on x86-64 Linux (Ubuntu 24.04). Commands and shells were also run on ARM64 Linux in an emulator (Debian 12). The screen was tried with openbox on X11 and with sway and labwc on Wayland, on displays without a real monitor, and not on ARM64. Slow, cut and blocked links were simulated. None of the SDKs has been tried on a real Raspberry Pi, Jetson or ESP32 yet, nor on Windows or macOS. The ESP-IDF code has only been compiled for the ESP32, S3 and C3, and the Arduino library only through ESP-IDF.
