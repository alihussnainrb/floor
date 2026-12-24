Floor Connect now shows a Linux device's screen: live, with its mouse and keyboard, or as a picture. floor-agent takes the picture itself, so there's nothing else to install.

| For | Get |
|---|---|
| A Linux device without a program of its own (PC, Raspberry Pi, Jetson) | `floor-agent-0.4.0-linux-x86_64.tar.gz`, or `-aarch64` for ARM64. [How to install it](https://usefloor.dev/docs/services/floor-connect) |
| Your own program on Linux | In `Cargo.toml`: `usefloor-device = { git = "https://github.com/alihussnainrb/floor", tag = "device-sdk-v0.4.0" }`, with `features = ["connect"]` for Floor Connect |
| ESP32 with ESP-IDF 5.1 or later | `floor-esp-idf-example-0.4.0.zip`, a whole project. For your own project, unzip `floor-device-c-0.4.0.zip` into `components/` and add `floor_device` to `PRIV_REQUIRES` |
| ESP32 with the Arduino core 3.x | `FloorDevice-0.4.0.zip`: *Sketch › Include Library › Add .ZIP Library* |
| Any other C99 firmware | `floor-device-c-0.4.0.zip`, with CMake or your own build |

**What changed**

- **floor-agent:** shows the screen of the user under `[connect]`, on X11 and on Wayland with labwc, sway and others that have wlroots' protocols (Raspberry Pi OS). GNOME and KDE on Wayland can't be shown: use their Xorg session. [What it does and doesn't do](https://usefloor.dev/docs/services/floor-connect#the-screen).
- **It's on after an update** if Floor Connect is on, for everyone in your team who can already open a shell on the device. Nothing on the device tells the person in front of it that somebody is looking. To keep the screen private, add `screen = false` under `[connect]` in `/etc/floor/agent.toml` right before you run the new version's `install`. Older versions don't know that line and won't start with it.
- **AI tools** can take a screenshot, only where a team owner has turned on **AI tools can control devices**.
- **Rust:** `ConnectPolicy::screen` names the command that shows the screen. Without it your program behaves as before.
- **C and Arduino:** only the version number changed.

**What it was tested on.** floor-agent was run from end to end against Floor on x86-64 Linux, with openbox on X11 and with sway and labwc on Wayland, on displays without a real monitor. The screen hasn't been tried on ARM64, a real Raspberry Pi or a Jetson yet.
