---
title: "Floor Connect"
description: "Open a shell on a Linux device, see and control its screen, run a command there or read its logs through Floor: from the console, the CLI or your AI tool, with no open port and no VPN."
---

Floor Connect reaches a Linux device through Floor: a Raspberry Pi in a cabinet, a Jetson on a pole, a PC on a shop floor. You open a shell, look at its screen and use its mouse and keyboard, run a command, read a file or read its logs, from the console, from the `floor` CLI or by asking your AI tool.

The device dials out to Floor, so it needs no open port, no fixed address and no VPN. Nothing listens on it. It answers only when its own program allows Floor Connect, and as the user that program picked.

## 1. Put a device on Floor

**floor-agent** is a ready program for a Linux device that has no program of its own on Floor. It claims the device, keeps it connected, reports its health (load, memory, disk, temperature) every minute and answers Floor Connect.

If the device already runs a program built with a [device SDK](/docs/services/device-sdk-rust), don't add floor-agent: a device has one connection. [Allow it in that program](#in-your-own-program) instead.

Make a claim code in the console (**Fleet › Devices › Pre-register claim codes**), then on the device:

```bash
V=0.4.0
curl -fsSL "https://github.com/alihussnainrb/floor/releases/download/device-sdk-v$V/floor-agent-$V-linux-$(uname -m).tar.gz" | tar xz

sudo ./floor-agent install \
  --url https://sl.floor.example \
  --project sl \
  --device SL-GW-0142 \
  --claim-code K4M7-77Q2-X9AB \
  --connect-as pi
```

- **`--url`** is your project's address: copy it from the project's settings in the console.
- **`--device`** is the hardware ID you want it to have on Floor.
- **`--claim-code`** lets it in at once if the code was made with auto-approve. Without a code it waits under **Waiting to join** until you let it in.
- **`--connect-as`** allows Floor Connect, as that user of the device. Leave it out and nobody gets a shell. If the device has a screen, name the user whose desktop is on it.

It installs itself as a systemd service that starts with the device. `journalctl -u floor-agent -f` shows what it says.

### Its config

The answers are in `/etc/floor/agent.toml`. After a change, run `sudo systemctl restart floor-agent`.

```toml
url = "https://sl.floor.example"
project = "sl"
device = "SL-GW-0142"
claim_code = "K4M7-77Q2-X9AB"

[connect]
enabled = true
user = "pi"
screen = true
```

`enabled = false` turns Floor Connect off on this device, whatever Floor says. `screen = false` keeps shells and commands and never shows the screen; leave the line out and it's shown. floor-agent runs as root, so it needs a `user` for shells and commands and won't guess one. `root_certificate = "/etc/floor/ca.pem"` trusts a certificate of your own, for a Floor you run yourself.

To update it, download a newer one as above and run `sudo ./floor-agent install` with no options. It keeps its config and is back in a moment. You can do that through Floor Connect too: the shell ends when floor-agent restarts, so connect again and check `floor-agent --version`. **From a version before 0.4, the update turns the screen on.** To keep it off, add `screen = false` under `[connect]` right before you run `install`.

To remove it, run `sudo systemctl disable --now floor-agent` and delete `/usr/local/bin/floor-agent`, `/etc/systemd/system/floor-agent.service`, `/etc/floor` and `/var/lib/floor`, then delete the device in the console.

### In your own program

With the Rust SDK, give the device a `ConnectPolicy` ([how](/docs/services/device-sdk-rust#a-shell-from-floor)). Use version 0.4 or later: older ones answer shells only, not commands, logs or files, and can lose their connection for some minutes every hour. For the screen, [say how it's shown](/docs/services/device-sdk-rust#the-screen). The C SDK hands your code each request ([how](/docs/services/device-sdk-c#a-shell-from-floor)).

## 2. Use it from the terminal or the console

```bash
floor connect sl/SL-GW-0142                      # a shell; Ctrl-] leaves it
floor connect sl/SL-GW-0142 -- df -h /           # one command
floor connect sl/SL-GW-0142 -- 'journalctl -u my-app -n 50 | grep -i error'
floor connect --timeout 120 sl/SL-GW-0142 -- ./selftest.sh
```

**A device that just dropped** gets up to 20 seconds to come back before Floor calls it offline, and Floor asks it again when it does. A shell that's open ends when the device's connection to it breaks, so run long jobs in `tmux` or as a service.

One command prints what it prints on the device and ends with its exit code, so it works in scripts. It's stopped after 30 seconds unless `--timeout` says otherwise (up to 300). `--json` gives the output, the errors and the exit code apart. Quote a command with pipes or `$`, or your own shell takes them first.

This needs version 0.7 or later of the CLI, which isn't released yet. Until it is, build the CLI from a checkout of Floor, or use the console or your AI tool. `floor --version` shows yours.

In the console, open the device and press **Connect**.

### The screen

When a device has a desktop or a kiosk on a screen, you can see that screen and use it, as with AnyDesk or RustDesk. There's nothing more to install: floor-agent takes the picture itself.

In the console, press **Connect**, then **Screen**. You only look at first. **Take control** gives you its mouse and keyboard, and **Stop control** goes back to looking. You can save a picture or fill your own screen with it.

From the terminal:

```bash
floor connect sl/SL-GW-0142 --screenshot             # saves SL-GW-0142-20261224-143005.jpg here
floor connect sl/SL-GW-0142 --screenshot=lobby.jpg   # saves it as lobby.jpg; - writes it to the output
floor connect sl/SL-GW-0142 --screen                 # opens the live screen in your browser
```

The screen needs floor-agent 0.4 or later on the device. `--screenshot` and `--screen` need version 0.7.1 of the CLI, which isn't released yet: until it is, build the CLI from a checkout of Floor, or use the console.

**Nothing on the device tells the person in front of it that you're looking.** Floor records who looked, when and for how long, but doesn't show that on the device. If people work at it, tell them, or set `screen = false`.

| The desktop | Can it be shown? |
|---|---|
| X11 (Xorg), with any desktop or window manager | Yes |
| Wayland with labwc, sway or another compositor that has wlroots' protocols, such as Raspberry Pi OS | Yes |
| Wayland with GNOME or KDE, such as Ubuntu's usual session | No. They only show a screen after somebody at it agrees. Pick **Ubuntu on Xorg** at the sign-in screen instead |
| No desktop: only a text console, or a program that draws straight to the display | No |

- **The desktop has to be that of the `[connect]` user.** The sign-in screen before it belongs to another user, so a device you want to see after a restart should sign in by itself.
- **Several monitors** come as one picture, laid out as they are on the device.
- **A screen that turned itself off** can still be shown. It's turned on first if the desktop needs that.
- **It carries pictures, the mouse and the keyboard.** Sound, copy and paste between the two computers, and sending files aren't in it.
- **A slow link gets fewer pictures a second**, not a picture that falls further and further behind.

Everyone in your team can do this. The console, the CLI and AI tools all go through the same checks.

## 3. Let your AI tool work on devices

[Connect your AI tool to Floor](/docs/build/mcp), then ask it about a device. Without any more setup it can **look**:

| Tool | What it does |
|---|---|
| `get_device` | says whether the device is online, answers Floor Connect and may be controlled by AI tools |
| `device_logs` | reads the system's logs: one service's, the last minutes', or only lines with some text |
| `device_diagnostics` | runs a health check: load, memory, disks, temperature, network, failed services, the busiest processes and kernel warnings |

To let AI tools **control** devices, a team owner turns on **AI tools can control devices** in the project's **Settings › Sign-in and access**. It's off until then, and it's for one project: staging and production each have their own. Then tools connected with **Look and change** can also use:

| Tool | What it does |
|---|---|
| `device_exec` | runs one command and answers its output, errors and exit code |
| `device_read_file`, `device_write_file` | read or replace a text file |
| `device_shell_open`, `device_shell`, `device_shell_close` | open a shell, type into it and read it, close it: for work of several steps, programs that ask questions and long jobs |
| `device_screenshot` | takes a picture of the screen and looks at it. It's behind the switch because a screen can show anything |

AI tools can't click or type on the screen, only see it.

Turning it off again ends what AI tools have open on the project's devices within half a minute.

Things to ask:

- "SL-GW-0142 keeps dropping off. Read its logs and tell me why."
- "Check the health of every gateway that's online. Is any disk nearly full?"
- "Restart the lamp controller on SL-GW-0142 and make sure it came back."
- "Take a screenshot of the lobby display. Is it showing the right page?"

Many AI tools give up on an answer after a minute. For anything longer, the tool should open a shell, start the job and come back to it.

**The switch covers AI tools that come through Floor's MCP server.** An AI tool that can run commands in your own terminal can also run `floor connect` there. It then acts as you, with your sign-in, and Floor can't tell the two of you apart. If that isn't what you want, don't let it run `floor`.

## What's kept

The device's page lists what was done on it under **Floor Connect activity**: who did it, through which AI tool, what they ran or which file they touched, when, for how long and how it ended.

Floor doesn't keep output, what was typed into a shell, what a file held, or what was on a screen. It does keep the text of each command, so **don't put passwords in one**. Put them in a file on the device.

## How it stays safe

- **The device decides first.** Its program allows Floor Connect or doesn't, and picks the user. Floor can't change either.
- **That user is the limit.** Whoever gets in can do what that user can. On Raspberry Pi OS, `pi` may use `sudo` without a password, so it's as good as root. For less, make a user of its own and name that one.
- **Each session needs a new ticket.** It works once, for a minute, and only for that device.
- **Access is checked again while a session is open.** Remove someone from the team, disconnect their AI tool or revoke the device, and the session ends within half a minute.
- **Sessions end by themselves:** after 30 minutes with nothing happening (10 for an AI tool's shell), and after 8 hours in any case. A device takes 3 at a time, a project 20.

## Which devices

| Device | State |
|---|---|
| Linux on x86-64 (PCs, industrial PCs) | Tested from end to end on Ubuntu 24.04 with systemd. The screen: with openbox on X11, and with sway and labwc on Wayland, on displays without a real monitor |
| Linux on ARM64 (Raspberry Pi with a 64-bit system, Jetson) | Tested on Debian 12 in an ARM64 emulator, not yet on a real Raspberry Pi or Jetson. The screen hasn't been tried on ARM64 |
| 32-bit Raspberry Pi OS | No ready program. The Rust SDK should build for it; we haven't tried |
| Windows, macOS | No ready program, and the SDKs haven't been tried there |
| ESP32 and other microcontrollers | They have no shell. Use [commands](/docs/services/devices-and-mqtt) and settings |

floor-agent is one file with nothing to install beside it, so the Linux version doesn't matter much. It needs systemd to install itself. On a device without systemd, write the config yourself and have your init system run `floor-agent run`.

Floor Connect doesn't forward ports or copy large files yet. A text file up to 1 MiB goes through the AI tools; for more, have the device fetch it from [Files](/docs/services/files).

## When it doesn't work

| What you see | What to do |
|---|---|
| "its own program doesn't answer Floor Connect" | The device is online, but Floor Connect is off in its program. With floor-agent, check `[connect]` in `/etc/floor/agent.toml` |
| "didn't answer within 45 seconds" | Its connection may have just died, or be very slow: try again in a minute. Otherwise the device's program heard the request and didn't take it. Look at `journalctl -u floor-agent` on the device. A program built with an SDK older than 0.3 answers only shells |
| "doesn't show its screen" | Its floor-agent is older than 0.4, or its config says `screen = false` |
| "the desktop open on this device isn't …'s" | Set `user` under `[connect]` to the user who is signed in at the screen |
| "is offline" | The device has had no connection to Floor for at least 15 seconds. Its page says when it dropped. floor-agent keeps trying, at least once a minute, so check the device's power and network, then `journalctl -u floor-agent` on it |
| The device drops at the same time every hour | Its floor-agent or SDK is older than 0.4 and stumbles when it renews its sign-in. Update it |
| Logs come back empty, or with a hint about permissions | The user may not read the system's journal. Add it to the group that may: `sudo usermod -aG systemd-journal pi` |
| "AI tools can read … not control its devices" | An owner hasn't turned on **AI tools can control devices** in this project |
| "this access token is read-only" | The AI tool was connected with **Look only**. Connect it again with **Look and change** |
| `[connect] needs a user` | Add `user = "…"` under `[connect]` in `/etc/floor/agent.toml` |
