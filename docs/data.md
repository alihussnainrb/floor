# Project databases and caches

Each project can have a Postgres database and a Valkey cache user on Floor's shared servers.
Products keep their current databases until they move to Floor; create these when a product is
ready.

## Databases

One Postgres 17 server (`timescale/timescaledb-ha`) holds every project database. For a
project `sl`, Floor creates:

- a database named `sl`, owned by
- a login role `sl_app` with no superuser, `CREATEDB`, `CREATEROLE`, replication or RLS bypass,
  limited to 20 connections by default.

Every database Floor creates refuses connections from other roles, and so does Floor's own
database, so `sl_app` can do anything inside `sl` and nothing outside it. Floor installs
extensions on request (it runs `CREATE EXTENSION` as the admin role): `timescaledb`, `postgis`,
`vector`, `pg_trgm`, `pgcrypto`, `citext`, `btree_gist`. Extensions are only ever added.

```bash
floor db create sl --ext timescaledb --ext postgis
floor db list
floor db url sl                      # postgres://sl_app:…@host:5432/sl
psql "$(floor db url sl)"
floor db update sl --ext pg_trgm --connection-limit 30
floor db migrate sl --source ./migrations   # sqlx-style <version>_<name>.sql files
floor db rotate-password sl          # open sessions stay connected
floor db delete sl --yes             # drops the database and its role
```

A project with a database or cache can't be deleted; delete those first.

Backups (continuous WAL to R2, point-in-time restore, restore drills) arrive in Phase 2d. Until
then, use `pg_dump`.

## Caches

Valkey gets one ACL user per project, named after it. The user may touch only keys and pub/sub
channels that start with `<project>:` (for `sl`: `sl:session:…`, `sl:ratelimit:…`), and may not
run admin or dangerous commands (`FLUSHALL`, `KEYS`, `CONFIG`, `INFO`, `DEBUG`, …). Use `SCAN`
with `MATCH sl:*` instead of `KEYS`. Clients that run `INFO` on connect (ioredis' ready check)
log a warning and carry on.

```bash
floor cache create sl
floor cache url sl                   # redis://sl:…@host:6379
floor cache rotate-password sl
floor cache delete sl --yes          # removes the user, its clients and every sl:* key
```

Valkey keeps users in memory only. floord re-applies every project's user at startup and every
minute, so after a Valkey restart caches show *Restoring* for up to a minute and then recover.

## Fetching credentials from a product backend

Instead of copying the URL into the product's env, a backend can fetch it at startup with one
of its project's **service clients** (Projects → *project* → Sign-in clients → kind *Service*):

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

Floor keeps each password sealed under the master key (bound to the project), so operators and
the project's service clients can fetch it again; rotating the master key will re-seal them.
