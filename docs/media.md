# Media

Floor runs one MediaMTX for every project. Devices push camera streams to it; dashboards and
apps watch over WebRTC (WHEP). Floor's `media` module is the control plane on top:
- **Cameras**: which streams exist.
- **Viewer leases**: on-demand cameras push only while someone watches, which saves site
  uplink.
- **Viewer tokens**, **live status**, **snapshots** and **recording**.

**MediaMTX runs only while a project has a camera.** With `unit` set (`install.sh` sets it), floord
starts `mediamtx.service` when the first camera is added, before it tells the device to push, and
stops it after the last one is deleted: about 40 MB saved on a server without cameras. The console and
`floor media status` say it's off rather than down. A device can't publish while it's off, but a
stream that isn't a camera can't be watched either.

## Cameras

A camera is a stream one of the project's devices pushes to `<project>/<device>/<stream>`:

```bash
floor media add sl gate-1 --device SL-CAM-01 --stream cam1 --label "Gate 1 entry"
floor media add stc parc-n1 --device STC-EDGE-03 --stream n1 --always-on
floor media add sac gate-2-exit --device SAC-GW-2 --stream exit --record --record-days 7
floor media cameras
```

| Mode | Pushes |
|---|---|
| on demand (default) | While a viewer lease names it, and 30 s after the last one ends |
| `--always-on` | All the time |
| `--record` | All the time, and MediaMTX records it |

Status comes from MediaMTX's API every 5 s:

| Status | Means |
|---|---|
| `live` | Publishing, at or above `weak_kbps` (default 300) |
| `weak` | Publishing below it |
| `starting` | Asked to push, nothing yet |
| `offline` | Asked to push for over 30 s and nothing arrives (the device or its uplink is down) |
| `idle` | Nobody is watching an on-demand camera |

## What the device does

Floor tells each device which of its streams to push through its **desired config**: the
`media.push` setting lists stream names, and it changes as leases come and go:

```json
{ "version": 12, "config": { "media.push": ["cam1", "cam3"] } }
```

The device starts a pusher for each listed stream and stops the ones no longer listed. It
pushes with its own device token, which MediaMTX only accepts under `<project>/<hardware_id>`:

```bash
# RTSP
ffmpeg … -f rtsp "rtsp://floor.example:8554/sl/SL-CAM-01/cam1?jwt=<device token>"
# SRT (stream id)
srt://floor.example:8890?streamid=publish:sl/SL-CAM-01/cam1:jwt:<device token>
```

`floor devices simulate sl --hardware-id SL-CAM-01 --claim-code … --stay 600 --camera ffmpeg`
does exactly this with a test pattern.

## Watching: viewer leases

A product's backend opens a lease for its viewer and hands the player the WHEP URLs and the
token:

```http
POST /v1/projects/stc/media/leases
{ "cameras": ["parc-n1", "parc-n2"], "viewer": "Bilal Ahmed" }

→ { "id": "01a1…", "token": "eyJ…", "expires_at": "…", "renew_every_secs": 30,
    "cameras": [{ "name": "parc-n1", "whep_url": "https://media.example.com/stc/STC-EDGE-03/n1/whep" }, …] }
```

- **Playing.** The player POSTs its SDP offer to `whep_url` with
  `Authorization: Bearer <token>` (WHEP). Media then flows straight to MediaMTX over
  WebRTC/ICE.
- **Renewing.** Call `POST …/leases/{id}/renew` every 30 s; it returns a fresh token. An
  unrenewed lease lapses after 60 s, and the cameras stop 30 s later.
- **Ending.** `DELETE …/leases/{id}` when the viewer leaves.
- **Control-room walls.** `"pinned": true` makes a lease last until it is ended.
- **What the token allows.** Only `read` and `playback` on the lease's cameras, for 10 minutes;
  MediaMTX checks it against Floor's JWKS. Devices can only publish, and floord uses MediaMTX's
  API with a token of its own. Nothing about MediaMTX is open except its metrics.

```bash
floor media watch stc parc-n1 parc-n2     # opens, prints URLs and token, renews until Ctrl-C
floor media leases
```

**WHEP URLs.** `whep_base` is floord's public URL by default (`install.sh` sets it). On
floord's own hostname the gateway sends WebRTC paths (`/<path>/whep`, `/<path>/whip` and the
session a `Location` names) to MediaMTX, and everything else to floord. A product's site plays
them from its own origin: MediaMTX answers the CORS preflight. A separate media hostname works
too: `floor gateway add media.example.com --kind media`, with `whep_base` set to it.

## Snapshots

```bash
floor media snapshot sl gate-1 -o gate-1.jpg
```

`GET /v1/projects/{p}/media/cameras/{name}/snapshot` returns one JPEG frame, read by ffmpeg from
MediaMTX's RTSP listener.
- **Idle cameras** are woken with a short internal lease, waited for (up to 15 s) and let go
  again; about 3–4 s in practice.
- **Caching.** A snapshot from the last 10 s is served again (`?max_age=`).

## Recording

`--record` cameras push all the time. MediaMTX writes them in segments (`segment`, e.g. `5m`,
fMP4) under its recordings folder.
- **Upload.** Once a segment is finished, floord uploads it to the project's blob storage as
  `media/recordings/<camera>/<date>/<start>.mp4`, deletes the local file, and lists it with a
  signed link:
  ```bash
  floor media recordings sac gate-2-exit
  ```
- **Retention.** Uploads older than the camera's `record_days` are deleted. Without blob
  storage, segments stay on MediaMTX's disk and MediaMTX deletes them after `record_days`.

## Configuration

```toml
[media]
api_url = "http://127.0.0.1:9997"             # MediaMTX's API
whep_base = "https://floor.example.com"       # what viewers reach: floord's public URL, or a media route
rtsp_url = "rtsp://127.0.0.1:8554"            # for snapshots
ffmpeg = "ffmpeg"                             # unset: no snapshots
mtx_recordings_path = "/recordings"           # the recordings folder as MediaMTX sees it
recordings_dir = "/var/lib/floor/recordings"  # the same folder as floord sees it
segment = "5m"
unit = "mediamtx.service"                     # floord runs it while a project has a camera; unset or "": it always runs
weak_kbps = 300
```

MediaMTX's `mediamtx.yml` must check JWTs against Floor's JWKS with only metrics excluded, as
in `deploy/mediamtx/mediamtx.yml`.

## Not built yet

- **Webhooks**: `camera.online` and `camera.offline` events to products.
- **Periodic thumbnails** for the console grid; snapshots are on request for now.
- **Ending live views**: an ended lease doesn't cut off a WebRTC session already playing; the
  token only stops new ones.
- **Console screen**: the design (Media: cameras and viewer leases) is approved; the screen
  isn't built.
- **Playback in a browser**: WHEP's auth and SDP exchange are tested, and frames are checked
  through RTSP; an end-to-end WebRTC session in a browser hasn't been run yet.
