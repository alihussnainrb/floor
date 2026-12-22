# Releases: firmware and edge models

Product CI builds and signs firmware (ESP32 images, RAUC bundles, Jetson packages) and edge AI
models (ONNX, TensorRT engines, NCNN). Floor checks the signature, stores the file in the
project's blob storage, and rolls it out to one device type in rings: it pauses itself when too
many devices fail.

## 1. Register the signing key (once)

```bash
openssl ecparam -name prime256v1 -genkey -noout -out sl-fw.key   # keep in CI secrets, never in git
openssl ec -in sl-fw.key -pubout -out sl-fw.pub
floor releases keys add sl sl-fw-2026 sl-fw.pub
```

- **Fingerprint.** Floor shows the key's SHA-256 fingerprint; compare it with
  `openssl pkey -pubin -in sl-fw.pub -outform DER | sha256sum`.
- **Revoking.** `floor releases keys revoke sl sl-fw-2026` stops accepting new uploads signed
  with it.

## 2. Upload from CI

```bash
openssl dgst -sha256 -sign sl-fw.key -out gw.bin.sig gw.bin
floor releases upload sl sl-gateway 3.0.12 gw.bin --sig gw.bin.sig --channel beta --notes "fixes MQTT reconnect"
```

The upload takes three steps:
1. **Announce.** The CLI hashes the file and sends the size, SHA-256 and signature. Floor
   checks the signature against the project's active keys straight away; a wrong key or file
   stops here.
2. **Upload.** The file goes straight to blob storage through a signed URL, not through floord.
3. **Verify.** Floor reads the file back and checks size, hash and signature. The release is
   then `verified` (signed by `sl-fw-2026`) or `rejected` with the reason.

- **Target and kind.** `target` is the device type, matched against each device's `kind` (set
  when it claims). `--kind model` uploads an edge model the same way.
- **Uniqueness.** A version can be uploaded once per target and kind.
- **CI credentials.** CI uses a project service token (`floor clients`), so it can upload and
  roll out without an operator.

## 3. Roll out

```bash
floor releases rollout sl sl-gateway@3.0.12                  # rings 5, 25, 100 %; soak 60 min
floor releases rollout sl sl-gateway@3.0.12 --rings 10,100 --soak 120 --fail 5 --install 15
floor releases show sl sl-gateway@3.0.12
floor releases pause sl sl-gateway@3.0.12 --reason "load-shedding in Gulberg"
floor releases resume | advance | abort sl sl-gateway@3.0.12
```

- **Who gets it.**
  - Every active device of the type on the release's channel: `stable` reaches every device of
    the type, `beta` only devices labelled `channel=beta`. `--device` narrows it to a list.
  - Devices are split into rings by a shuffle fixed per release; the first ring always has at
    least one device.
- **Rings.**
  - Each device of the open ring gets an offer.
  - When every device of the ring has installed or failed, the ring **soaks** for
    `soak_minutes`, then the next ring opens.
  - After the last ring the rollout is `complete`.
- **Failures.**
  - A device fails when it reports `failed` or `rolled_back`, or doesn't report within
    `install_minutes`.
  - When failed devices reach `fail_percent` of those attempted, the rollout **pauses itself**
    and says why. Floor emails the person who started it (or the team's owners, when a backend or
    CI did) and sends the project's webhooks `release.paused`. `release.completed` goes out when a
    rollout finishes ([webhooks.md](webhooks.md)).
  - **Resuming** accepts the failures so far, so only new ones count toward the next pause.
- **Advance** skips the soak and opens every remaining ring.
- **Abort** is final; devices that haven't started have their offer withdrawn.

Every step is in the release's timeline: who started, paused and resumed it, rings finishing,
and each failure with the device's reason.

## On the device

Offers arrive **retained** on `<project>/<device>/ota`, so a device that was offline gets it
when it reconnects:

```json
{ "release": "01a1…", "target": "sl-gateway", "kind": "firmware", "version": "3.0.12",
  "url": "https://…signed…", "sha256": "7c41…", "size": 1268736,
  "signature": "MEUCIQ…", "key": "sl-fw-2026", "offered_at": 1794479000 }
```

The device then:
1. **Downloads** from `url`, a signed link valid 7 days; Floor isn't in the download path.
2. **Checks** the SHA-256, and verifies `signature` (ECDSA P-256 over SHA-256, DER) with the
   public key it was built with.
3. **Installs** with its own A/B mechanism: ESP32 OTA partitions, RAUC, Jetson bundles.
4. **Reports** on `<project>/<device>/ota/status`:

```json
{ "release": "01a1…", "state": "downloading", "progress": 40 }
{ "release": "01a1…", "state": "installing" }
{ "release": "01a1…", "state": "installed", "version": "3.0.12" }
{ "release": "01a1…", "state": "failed", "error": "flash write error" }
{ "release": "01a1…", "state": "rolled_back", "error": "watchdog reset after boot" }
```

When a device reports installed or failed, Floor clears the retained offer. For firmware,
`installed` also updates the device's firmware version.

`floor devices simulate sl --hardware-id SL-GW-0901 --kind sl-gateway --firmware 3.0.10 --ota`
acts out the device side (`--ota-fail` reports every install as rolled back).

## API

| | |
|---|---|
| `POST /v1/projects/{p}/signing-keys`, `GET`, `DELETE …/{name}` | Keys |
| `POST /v1/projects/{p}/releases` | Announce; returns the release and an upload URL |
| `POST …/releases/{id}/verify` | Read the upload back and check it |
| `GET …/releases`, `GET …/releases/{id}` | With rollout, devices and timeline |
| `POST …/releases/{id}/rollout` | Start; then `/pause`, `/resume`, `/advance`, `/abort` |
| `GET /v1/admin/releases` | Every project's releases (operators) |

## Not built yet

- **Narrower targeting**: maintenance windows, and targeting by site labels other than
  `channel`.
- **Gateway relaying**: firmware for child nodes relayed by gateways (street-lights' LoRa
  switches) still goes through the gateway's own product logic.
- **Device agents**: `floor-agent` for Linux devices and the ESP32 component are separate
  pieces of work; the protocol above is what they speak.
- **Console screens**: the Releases list and rollout designs are approved; the screens aren't
  built.
