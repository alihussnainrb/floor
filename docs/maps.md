# Maps

Inlights Maps runs inside floord. It answers the maps hostnames (`maps.inlights.ai`) with the
same version 1 API that mapsd had. That contract is `docs/api.md` and `docs/layers.md` in
`inlights-maps`, so a product changes nothing but, at most, the host.

| What | How Floor does it |
|---|---|
| Map keys | Checked on every request: the site a browser key comes from, and its rate. Counted per key and day. |
| `/v1/style.json` | The basemap's style with every layer the key can see added on top. Our icons are merged into the sprite. |
| Basemap tiles | Read straight from the map data's `area.pmtiles`. No Martin. |
| Things tiles | Made by PostGIS (`maps.things`) in Floor's own Postgres. |
| Search, routes | Forwarded to Photon and Valhalla, which publish no ports of their own. |
| Layers and things | In the `maps` schema, with status, live values, sync and history. |
| Live | `GET /v1/live` (SSE). Each change also goes to the owner's Floor project on the realtime hub, as `app:maps.<layer>`. |

## Setting it up

```toml
[maps]
hostnames = ["maps.inlights.ai"]
public_url = "https://maps.inlights.ai"   # what the style's URLs start with
data_dir = "/var/lib/floor/maps"          # see "Map data"
valhalla_url = "http://valhalla:8002"     # unset: routes answer 503 not_configured
photon_url = "http://photon:2322"         # unset: search answers 503 not_configured
data_project = "maps"                     # whose blob storage holds map data versions
restart = ["floor-valhalla-1", "floor-photon-1"]   # restarted after switching map data
```

- **Valhalla and Photon** run in Floor's compose stack, under the `maps` profile. They have the
  memory caps mapsd's server had: Valhalla 768 MB, Photon 1 GB. Martin is gone: floord reads
  the basemap itself.

- **The gateway** routes the hostname to floord. floord answers it before its own API sees the
  request, since the maps API has its own `/v1`.
- **In dev**, it's `maps.localhost`: browsers resolve any `*.localhost` to this machine, and floord
  answers it on port 8080.
- **`GET /healthz` on the maps host** reports:
  - whether the database answers;
  - which map data version is current;
  - whether tiles, routes and search answer.

## Owners and keys

**Owners.** A layer's id starts with its owner: `traffic.junctions` belongs to `traffic`.
- The owners are mapsd's products: `maps` (the platform's own), `traffic`, `street-lights`,
  `parking` and `public-app`.
- An owner can be linked to a Floor project. That project's realtime hub then gets the owner's
  changes.

**Keys** look like `ilm_<s|b|p>_<32 characters>` and are kept only as SHA-256.

| Kind | For | Sees |
|---|---|---|
| server | The product's backend. Never from a browser. | Shared and its own private layers. Alone, it may change its owner's layers, and read `/v1/data/*` and the routing actions other than `route`. |
| browser | The product's web map, from the sites it names (`https://*.inlights.ai`). | Shared and its own private layers. |
| public | Anyone's map. | Only public layers, with only their public fields. |

- **Rates.** Each key has its rate in requests a minute, with bursts of a quarter of that (at
  least 60). Over it, a request gets `429` with `Retry-After`.
- **Rotating** a key makes a new secret. The old one keeps working for 24 hours.
- **Revoking** stops a key at once.

**Operators.** A Floor operator's bearer token works on the maps host too, with no key. The
console's map sees every layer that way, the platform's signals included.

## The console's Map section

Four tabs:

| Tab | What it shows |
|---|---|
| Live map | Every layer on the basemap, the platform's signals too. Layers can be shown or hidden. Search finds things, and live changes recolour them at once. A thing opens with its live value, properties and history. Operators can remove the platform's own things here. |
| Layers | Each layer: who sees it, its counts per status, and when it last synced. The style editor sets the name, visibility, drawing (icon, live phases or signal head), icon, minimum zoom, labels, status colours and words, and public fields. |
| Keys & usage | Keys with their sites, rates and the last week's requests. You can make, rotate and revoke keys, and a new secret is shown once. A banner warns about old secrets still in their 24 hours. Also: requests a day, and linking owners to projects. |
| Map data | The basemap, routes, search and live services. Versions can be switched, with progress, or rolled back. The signals can be seeded, and the merged icons are shown. |

- **The console's map runs on the maps hostname.** It fetches the style, tiles and the live
  stream there with the operator's own token. So in production the console needs to reach that
  hostname, as browsers do.
- **The live stream** is read with `fetch` rather than EventSource, since EventSource cannot
  send the token.
- **Without map data**, things are drawn on a plain ground.

## Operator API (`/v1/maps`, on the Floor API)

| Route | What |
|---|---|
| `GET /v1/maps/status` | Map data version and its problems, services, counts, live listeners |
| `GET`, `POST /v1/maps/owners`; `PATCH /v1/maps/owners/{id}` | Owners, linked to a project by `project` (a slug; `""` unlinks) |
| `GET /v1/maps/layers`; `PATCH /v1/maps/layers/{id}` | Layers with counts per status; name, visibility, public fields, style |
| `POST /v1/maps/layers/maps.signals/seed` | Seed the signalised junctions from the map data's `lights.json` |
| `GET /v1/maps/features`; `GET /v1/maps/features/{layer}/{id}` | Things (as `/v1/features`); one with its last 20 events |
| `PUT`, `DELETE /v1/maps/layers/{layer}/features/{id}` | The platform's own layers only; a product's are its server key's |
| `GET`, `POST /v1/maps/keys`; `PATCH /v1/maps/keys/{id}` | Keys; a new key's secret is shown once |
| `POST /v1/maps/keys/{id}/rotate`, `…/revoke` | A new secret (the old one works 24 more hours), or stop now |
| `GET /v1/maps/usage?days=30` | Requests per key, day and class, with errors and rate-limited |

These are recorded in the audit log like every other operator change. A layer a product's key
makes is recorded as `maps.layers.create`.

## Map data

One version of the monthly OpenStreetMap build (inlights-maps `build/build-data.sh`) lives on
local disk:

```text
<data_dir>/current -> <version>/      (or data_dir is the version itself)
  area.pmtiles     the basemap
  area.json        {"version", "name", "bbox"}
  aliases.json, lights.json
  assets/style.json (a template), assets/fonts/, assets/sprites/v4/light*
```

- **New versions are picked up by themselves.** floord looks at the directory at most every 30
  seconds, so pointing `current` at a new version needs no restart.
- **Versions are fetched from blob storage.** The monthly build uploads each version as one tar
  of its files, to `maps-data/<version>.tar` in the data project's blob storage:

  ```sh
  tar -C out/2026-12-01 -cf 2026-12-01.tar .
  floor storage put maps maps-data/2026-12-01.tar 2026-12-01.tar   # multipart above 64 MiB
  ```

- **`floor maps use 2026-12-01`** switches to a version. floord then:
  1. downloads and unpacks it beside the others;
  2. points `current` at it;
  3. keeps the previous version for a rollback, and removes older ones;
  4. restarts the containers in `restart`, since Valhalla and Photon read their data only at
     start.

  `floor maps data` lists the versions and follows a switch in progress. Rolling back is
  `floor maps use <the previous version>`, which is already on the server.
- **Where symlinks are not allowed** (Windows without developer mode), a `current-version` file names
  the version instead.
- **The sprite** is merged with our icons once per version. Its name carries a hash, so maps never
  mix an old sprite with a new style.
- **Without map data**, things, keys and live values still work. The style, basemap tiles, fonts
  and sprites answer `503 no_map_data`.

## Signals

`maps.signals` is the platform's layer of every signalised junction in OpenStreetMap.
- **Linking.** A junction is `linked` while any product's thing names it in
  `properties.signal_id`, and `unmanaged` otherwise. This is kept up to date after every write.
- **Where it's drawn.** Only the console's map draws this layer. A product's map shows the
  junctions it runs through its own layer.

## Live values from devices

A device can send its live values over MQTT instead of its product's backend calling the API. A
junction controller, for example, can send the aspects it shows. It publishes to
`<project>/<device>/maps/live` with what `PATCH /v1/layers/{layer}/live` takes, plus the layer:

```json
{"layer": "traffic.signals", "at": "2026-11-13T10:00:00Z", "features": {"S1": {"aspect": "red"}}}
```

- **Only the owner's devices.** floord takes these only from devices of the Floor project that
  owns the layer.
- **Same rules as the API.** Older values are stale, and unknown things are left alone.

## Moving from maps.inlights.ai

1. **Set up Floor's side.**
   - Set up `[maps]` on the Floor server.
   - Start the `maps` compose profile.
   - Upload the current map data version and `floor maps use` it.
   - Link each owner to its Floor project: `floor maps link traffic stc`.
2. **Import.** On the Floor server, run `floord maps-import --from <mapsd database URL>`, through
   an SSH tunnel to the maps server's Postgres. This brings over:
   - mapsd's products as owners;
   - its keys, with their hashes, so every product's key keeps working;
   - its layers and things, the last 30 days of history, and usage.
3. **Check.** Check a product's map against Floor before the switch: point a test build at
   floord's maps hostname, or send a request with `Host: maps.inlights.ai` straight to the
   server.
4. **Switch.** Add the gateway route for `maps.inlights.ai` to floord, then point its DNS record
   at the Floor server.
5. **Import again.** It is safe to run twice: things changed on Floor since are newer, so they
   stay, and history doesn't double. This catches the writes made on mapsd during the switch.
6. **Retire the old server.** Once mapsd's logs show no more requests, stop it and retire the
   Lightsail instance.

Neither part of mapsd's dashboard comes over:
- **Its users.** Floor's operators and the console replace them.
- **Its audit.** Floor's audit log records from the move on.
