---
title: "Devices on a map and geofences"
description: "Give a device type a position (reported in telemetry or set by hand), see the fleet live on Fleet › Map, and run rules when devices arrive in or leave a geofence."
---

This page shows how devices get a position, how geofences turn their moves into events that rules act on, and which basemap the maps draw on. You need devices that already send telemetry (see [Devices and MQTT](/docs/services/devices-and-mqtt)).

## 1. Give a device type a position

Each device type gets its position one of three ways. Pick it on the type's page in the console, under **Where its devices are**:

| Source | For | How |
|---|---|---|
| Reported | things that move: trucks, trackers, phones | two of the type's telemetry fields are the latitude and longitude in degrees. Accuracy (metres), heading (degrees) and speed (km/h) are optional fields too |
| Set by hand | things that stay put: cold rooms, gateways, lamps | someone places each device on its page, or a backend calls the API below |
| None | the default | devices of the type stay off the map |

A device that reports its position needs nothing new in the firmware: it keeps publishing telemetry, and Floor reads the fields named for its type each time a reading arrives. If the type's fields look like a position (`gps.lat` and `gps.lon`, say), the console suggests them.

Floor keeps each device's newest position and, for reported positions, a trail: a point once the device has moved at least 25 m, kept 30 days. Both numbers can be changed per type.

The same setting through the API:

```bash
curl -X PUT https://app.usefloor.dev/v1/projects/coldchain/device-types/truck/position \
  -H "authorization: Bearer $FLOOR_TOKEN" -H "content-type: application/json" \
  -d '{"source": "reported", "lat": "gps.lat", "lon": "gps.lon", "speed": "gps.kmh", "keep_days": 30, "min_move_m": 25}'
```

And a position set by hand (the device's ID or hardware ID):

```bash
curl -X PUT https://app.usefloor.dev/v1/projects/coldchain/devices/CR-N-05/position \
  -H "authorization: Bearer $FLOOR_TOKEN" -H "content-type: application/json" \
  -d '{"lat": 33.6938, "lon": 73.0652}'
```

## 2. See the fleet on the map

**Fleet › Map** shows every placed device, live: alerting devices in orange, offline in grey, the rest in green. Reported positions are circles, with an arrow when the device is moving; positions set by hand are squares. Click a device for its position, speed, the geofences it's in and its trail.

`GET /v1/projects/{project}/map` returns the same data: devices with their positions and status, geofences, device types and the map settings.

## 3. Draw a geofence

A geofence is an area on the map: a polygon (3 to 200 corners) or a circle. Draw one with **Add a geofence** on the map. Each has:

- a title, and a name made from it that rules use (`north-depot`);
- the device type it watches, or every type with a position;
- a wait: a device counts as crossed only once it has been on the new side this long, 30 s by default, so one position that jumps over the edge doesn't count.

Floor records each crossing (kept 90 days) and checks devices again when a geofence is saved, without counting that as a crossing. Positions set by hand cross straight away.

## 4. Act when devices cross

A rule can start from a geofence instead of a telemetry field. `when` is `inside` or `outside`; with `for`, the rule fires only once a device has stayed on that side that long:

```toml
name     = "truck-left-depot"
severity = "warning"

[trigger]
geofence    = "north-depot"
device_type = "truck"

[condition]
when = "outside"
for  = "0s"

[group]
by          = "device_id"
clear_after = "0s"

[[action]]
type  = "open_alert"
title = "{device} left the north depot"
```

`when = "inside"` with `for = "2h"` catches a truck waiting at the depot for over two hours. In the console, open a geofence and pick **New rule** to start from this template. The rule's test replays the last day's crossings, like any rule.

Readings of a geofence also reach the rules engine as `geofence.<name>`: 1 inside, 0 outside.

## 5. Choose the basemap

Settings › **Map** sets what every map in the project draws on:

- **OpenFreeMap**, the default: free, no key, light and dark.
- **A map provider's style**: any MapLibre style URL (MapTiler, Stadia, your own). `{key}` in the URL is replaced by the key you enter. Every visitor's browser sees the key, so restrict it to your own addresses at the provider.

The same card sets where the map opens (all devices, or a set view), light or dark, and kilometres or miles.
