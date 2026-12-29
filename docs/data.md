# Project data: databases, caches, KV and files

Each project can have a Postgres database and a Valkey cache user on Floor's shared servers,
and always has a durable KV namespace and a prefix in blob storage. Products keep their current
databases until they move to Floor; create these when a product is ready.

Everything a product's backend calls here works with an operator token or with one of the
project's own service tokens (see the end of this page).

## Databases

One Postgres 17 server (`timescale/timescaledb-ha`) holds every project database. For a
project `sl`, Floor creates:

- a database named `sl`, owned by
- a login role `sl_app` with no superuser, `CREATEDB`, `CREATEROLE`, replication or RLS bypass,
  limited to 20 connections by default (100 at most).

Every database Floor creates refuses connections from other roles, and so does Floor's own
database, so `sl_app` can do anything inside `sl` and nothing outside it. Floor installs
extensions on request (it runs `CREATE EXTENSION` as the admin role): `timescaledb`, `postgis`,
`vector`, `pg_trgm`, `pgcrypto`, `citext`, `btree_gist`. Extensions are only ever added. A function
or operator in `public` that has a built-in's name has to go first: an extension's setup script
could run it as the admin.

```bash
floor db create sl --ext timescaledb --ext postgis
floor db list
floor db url sl                      # postgres://sl_app:…@host:5432/sl
psql "$(floor db url sl)"
floor db update sl --ext pg_trgm --connection-limit 30
floor db migrate sl --source ./migrations   # sqlx-style <version>_<name>.sql files
floor db rotate-password sl          # open sessions stay connected; functions restart with the new one
floor db delete sl --yes             # drops the database and its role
```

A project with a database or cache can't be deleted; delete those first.

Every database on the server is backed up continuously with point-in-time restore over the last
7-14 days; see [backups.md](backups.md).

### SQL editor

The console's **Data > SQL editor** (and the API under `/v1/projects/{slug}/sql/…`) runs one
statement at a time against the project database, connected as the project's own role (`sl_app`),
never as a superuser.

| Route | |
|---|---|
| `POST sql/run` `{sql, write}` | Runs one statement. Reads (`write: false`, the default in the console) run in a `READ ONLY` transaction that always rolls back. |
| `POST sql/pending/{id}/commit` · `…/rollback` | A write runs inside a transaction and stops before the commit: the answer carries `pending {id, expires_at}`. Only the person who ran it can commit or roll back; after 60 s it rolls back by itself. |
| `POST sql/explain` `{sql}` | `EXPLAIN` without running the statement. |
| `GET sql/schema` | Tables, views and their columns (primary keys marked). |
| `GET sql/history?limit=` | The project's last runs (kept 30 days). |
| `GET/POST sql/queries`, `PUT/DELETE sql/queries/{id}` | Saved queries, shared by the project (names unique, 500 at most). |

Limits: 30 s statement timeout, 10 s lock timeout, the first 1,000 rows (the rest are counted),
values cut at 10,000 characters, 3 writes waiting and 3 statements at once per project (32 and 16
across Floor). An answer of more than 32 MB is cut off: a read keeps the rows it had (`more: true`),
a write fails and changes nothing.
Transaction control and session statements (`BEGIN`, `COMMIT`, `SET`, `COPY`, `VACUUM`, `LISTEN`…)
are refused, and Postgres itself refuses more than one statement. Every run, explain, commit and
rollback is written to `data.sql_runs` and to the audit log (`sql.read`, `sql.write`, `sql.explain`).
Errors come back as `error {message, code, line, column}` with HTTP 200, so the editor can mark the line.

## Caches

Valkey gets one ACL user per project, named after it. The user may touch only keys and pub/sub
channels that start with `<project>:` (for `sl`: `sl:session:…`, `sl:ratelimit:…`), and may not
run admin or dangerous commands (`FLUSHALL`, `KEYS`, `CONFIG`, `INFO`, `DEBUG`, …). Use `SCAN`
with `MATCH sl:*` instead of `KEYS`. Clients that run `INFO` on connect (ioredis' ready check)
log a warning and carry on.

What the key pattern can't stop:
- **Key names show through `SCAN`.** It names no key, so `SCAN` without `MATCH` lists every
  project's key names (not their values).
- **Some commands are refused instead.** `RANDOMKEY` and `PUBSUB CHANNELS`/`NUMPAT` are refused
  for the same reason. So are functions (`FUNCTION`, `FCALL`) and `SCRIPT FLUSH`/`KILL`, because
  every project shares them. Lua scripts (`EVAL`, `EVALSHA`, `SCRIPT LOAD`) work, on the
  project's own keys.
- **Real isolation means a separate Valkey.** Keep secrets out of key names. A project that needs
  more isolation than this gets its own Valkey.

```bash
floor cache create sl
floor cache url sl                   # redis://sl:…@host:6379
floor cache rotate-password sl
floor cache delete sl --yes          # removes the user, its clients and every sl:* key
```

Valkey keeps users in memory only. floord re-applies every project's user at startup and every
minute, so after a Valkey restart caches show *Restoring* for up to a minute and then recover.

## KV

Durable key-value storage in Floor's Postgres, one namespace per project (its slug). Values are
opaque bytes stored with their `Content-Type`, up to just under 1 MiB, and can expire. Use it
for config, feature flags, device settings, small documents; use the cache for hot or throwaway
data and blob storage for files.

```http
PUT {floor}/v1/projects/sl/kv/config/poles/SL-0142?ttl=3600   # ttl optional, in seconds
Content-Type: application/json

{"dim": 40}
```

```http
GET    {floor}/v1/projects/sl/kv/config/poles/SL-0142   # the raw value, with its Content-Type
DELETE {floor}/v1/projects/sl/kv/config/poles/SL-0142
GET    {floor}/v1/projects/sl/kv?prefix=config/&limit=100&after=<last key>
```

Keys are 1-512 bytes and may contain `/`; escape other special characters in the URL. An
expired key reads as missing (`404`) and is removed within five minutes. Deleting a project
deletes its KV.

**Atomic operations** (from a backend, `cx.kv_set_nx`, `cx.kv_cas`, `cx.kv_incr`): the check
and the write are one transaction under the project's KV row lock, so concurrent writers
across replicas can't both win.

- Set if absent: an idempotency key or dedupe marker (`ttl` to forget it).
- Compare and swap: replace (or delete) only while the value is exactly what was read.
- Increment: an integer stored as text (`"41"`); absent counts as 0; `ttl` applies when it's
  created; a non-integer or an overflow is a 409.

**Locks and rate limits** (`cx.lock`, `cx.rate_limit`) live beside KV, in `data.locks` and
`data.rate_limits`:

- A lock has a holder (the backend's link), a TTL (1 s to 1 h) and a **fencing token** from one
  sequence, so each new holder's is larger. `renew` works only with the current token. A link
  that closes lets go of its locks at once; a floord restart lets go of every lock its earlier
  run's links held. Waiting (up to 25 s) retries with backoff and jitter. Metric:
  `floor_locks_total{outcome}` (acquired, busy, lost).
- A rate limit is a sliding window (the previous window's count weighted by how much of it
  still overlaps, plus this one's), decided under a row lock: exact under concurrency, never
  over. Windows 100 ms to 1 day; old rows are swept with expired KV keys. Metric:
  `floor_rate_limits_total{outcome}`.
- Scale: both are one indexed Postgres row per name or key. For a fleet of 1,000+ gateways
  that's fine for per-device or per-org limits on API calls; don't take a lock per MQTT
  message (batch instead).

```bash
floor kv namespaces
floor kv put sl config/dim --value '{"night":40}' --content-type application/json
floor kv get sl config/dim
floor kv list sl --prefix config/
floor kv delete sl config/dim
```

## Blob storage

One S3-compatible bucket holds every project's files under `<project>/`: Garage on the Floor
server in production (one node, one copy, about 30 MB of memory; `install.sh` sets it up,
reachable at `files.<floord's hostname>`, e.g. `files.app.usefloor.dev`, through the gateway; an
hourly second copy goes [to S3 with the backups](backups.md#the-projects-files)), and in development. Any other S3
store works the same way (Cloudflare R2, say). **File bytes never go through floord**: Floor
signs short-lived URLs and the client talks to the store directly.

Keys are relative to the project's prefix (`photos/2026/11/gate-1.jpg` is stored as
`sl/photos/2026/11/gate-1.jpg`): 1-900 bytes, no leading `/`, no `.` or `..` segments.

**Every upload says its size.** Each URL is signed for an exact `Content-Length`, so the store
refuses a body of any other length.

**Each project has a quota**, 50 GiB unless `[data.blob] project_quota_gib` says otherwise.
It covers:
- what the last usage scan counted (every 15 minutes);
- uploads signed since that scan;
- multipart uploads in progress.

An upload that wouldn't fit is refused with `409`; delete files first.

### Small files (one request)

```http
POST {floor}/v1/projects/sl/blobs/upload-url
{ "key": "photos/gate-1.jpg", "size": 48213, "content_type": "image/jpeg", "expires_in": 900 }
```

```json
{ "url": "https://…?X-Amz-Signature=…", "method": "PUT",
  "headers": { "Content-Type": "image/jpeg" }, "expires_at": "…" }
```

Send the file as the body of a `PUT` to `url` with those headers. One `PUT` is at most 5 GiB.
Clients set `Content-Length` themselves (browsers won't let a page set it), so it isn't listed
in `headers`. Downloads work the same way
with `POST …/blobs/download-url { "key": … }` (default 1 hour, at most 7 days), which returns a
`GET` URL you can also hand to a browser or a device.

### From a backend, without a URL

`cx.blob_get(key)`, `cx.blob_put(key, bytes, type)` and `cx.blob_head(key)` read and write
objects up to 3 MiB straight through the link (configs, reports, manifests). A put counts
toward the project's storage quota like an upload. Bigger objects use signed URLs.

### Large or resumable files (multipart)

For anything over about 100 MB, or uploads over unreliable links (camera clips, firmware
bundles over 3G), use S3 multipart. Each part is uploaded on its own, so a dropped connection
costs one part, not the whole file.

You give the file's `size` and a `part_size` (5 MiB to 5 GiB, default 16 MiB). Every part
is exactly `part_size` except the last, which is what's left. Each part's URL is signed for
its own length.

```http
POST …/blobs/multipart            { "key": "clips/cam1.mp4", "content_type": "video/mp4",
                                    "size": 734003200, "part_size": 16777216 }
  → { "key": "clips/cam1.mp4", "upload_id": "…", "part_size": 16777216, "parts": 44 }
POST …/blobs/multipart/sign       { "key": …, "upload_id": …, "part_numbers": [1, 2, 3] }
  → { "parts": [{ "part_number": 1, "url": "…" }, …] }      PUT each part's bytes to its URL
POST …/blobs/multipart/parts      { "key": …, "upload_id": … }   → the parts already stored
POST …/blobs/multipart/complete   { "key": …, "upload_id": … }   → the finished object
POST …/blobs/multipart/abort      { "key": …, "upload_id": … }
```

To resume, ask `multipart/parts` which parts the store has, sign and upload the rest, then
complete (without `parts`, Floor uses every part the store has). In browsers,
[Uppy](https://uppy.io/)'s S3 multipart plugin speaks this flow; set its `getChunkSize` to
the `part_size` Floor answered.

Uploading from a browser needs a CORS rule on the bucket: install.sh sets one on the server's
Garage (any origin, each URL being signed). Another store needs its own (R2's dashboard, say).

### Listing, deleting, lifecycle

```http
GET    …/blobs?prefix=photos/&limit=100&after=<next>
DELETE …/blobs/objects/photos/gate-1.jpg
```

Operators can give a project lifecycle rules: files under a path older than N days are
deleted, checked hourly. Floor counts each project's usage every 15 minutes (or on
**Count now** in the console).

```bash
floor blob info --scan
floor blob put sl ./firmware-3.0.11.bin --key firmware/3.0.11.bin   # multipart above 64 MiB
floor blob ls sl --prefix firmware/
floor blob get sl firmware/3.0.11.bin -o fw.bin
floor blob url sl firmware/3.0.11.bin --expires-in 86400
floor blob rm sl firmware/3.0.10.bin
floor blob rules sl --rule photos/=90 --rule snapshots/=30
```

Deleting a project deletes its files too, within a minute ([architecture](architecture.md#deleting-a-project)).

## Fetching credentials from a product backend

Instead of copying the URL into the product's env, a backend can fetch it at startup with one
of its project's **service clients** (*project* → Auth → Keys and URLs → Server keys):

```http
POST {floor}/oauth/token
Authorization: Basic base64(client_id:client_secret)
Content-Type: application/x-www-form-urlencoded

grant_type=client_credentials
```

```http
GET {floor}/v1/projects/sl/database/connection
Authorization: Bearer <access_token>
```

```json
{ "url": "postgres://sl_app:…@10.0.0.5:5432/sl", "host": "10.0.0.5:5432",
  "username": "sl_app", "password": "…", "namespace": "sl" }
```

`/v1/projects/sl/cache/connection` works the same way (`namespace` is the key prefix `sl:`).
A service token reaches only its own project (`403` elsewhere) and only these project routes;
deleting the client cuts its tokens off at once. The product then needs only `FLOOR_URL`,
`FLOOR_CLIENT_ID` and `FLOOR_CLIENT_SECRET`.

## Operating

```toml
[data]
# Postgres for project databases, as a superuser (creates roles and databases, installs
# extensions). Defaults to database.url.
postgres_url = "postgres://floor:…@127.0.0.1:5432/floor"
# host:port products reach it at, if different from the URL's.
postgres_host = "10.0.0.5:5432"
# Valkey as its default (admin) user. Unset turns project caches off.
valkey_url = "redis://:…@127.0.0.1:6379"
valkey_host = "10.0.0.5:6379"
```

```toml
[data.blob]
provider = "Cloudflare R2"                       # shown in the console
endpoint = "https://<account>.r2.cloudflarestorage.com"
# public_endpoint = "…"                          # if clients reach the store elsewhere
region = "auto"
bucket = "floor-blobs"
access_key_id = "…"
secret_access_key = "…"                          # FLOORD_DATA__BLOB__SECRET_ACCESS_KEY
# path_style = true                              # default; Garage needs it, R2 accepts it
```

Floor keeps each password sealed under the master key (bound to the project), so operators and
the project's service clients can fetch it again; rotating the master key will re-seal them.
