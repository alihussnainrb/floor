# F0 spike: native vs wasm vs Bun

Phase F0 of [the framework plan](../../docs/framework-plan.md): the same two SAC paths built
three ways, run behind the same stand-in for floord, measured the same way. The findings are in
[docs/framework-f0.md](../../docs/framework-f0.md).

| Piece | What it is |
|---|---|
| `sql/schema.sql` | A cut-down SAC schema at SAC's benchmark size: 1 organization, 4 gates, 8 lanes, 5,000 people, 8,000 vehicles, 25,000 visits, pg_trgm on plates |
| `native/` | The backend as the framework would run it: a Rust binary (Tokio, hyper, sqlx) serving HTTP on a Unix socket and talking to floord over the Floor link |
| `bun/` | The same on Bun with postgres.js, as SAC runs today |
| `wasm/`, `wit/` | The same as a wasm component; SQL and Floor calls go through host interfaces |
| `sim/` | `f0-sim`: floord's part (the gateway forwarding with the caller's org, the Floor link, the swap) and the load; it also hosts the wasm component, the way floord's runtime would |

All three run the same SQL text.

## The two paths

- **History page** (`GET /api/visits?limit=50[&before=<id>]`): a page of visits joined with
  vehicles, people, lanes and gates, plus the total count. Through the gateway: the token is
  checked, and the backend gets the caller's org in `x-floor-org`.
- **Gate event** (an MQTT trigger on `sac/<device>/events`): dedup by event id, the lane, a
  transaction with `pg_advisory_xact_lock` per lane, the vehicle by plate (exact, then trigram
  similarity), entry/exit pairing into visits, the decision, the event row; then
  `devices.command open_gate` and `realtime.publish` back to floord, and an ack. The clock runs
  from floord sending the trigger to floord receiving `open_gate`.

Events are 85% known plates, 10% one-character misreads (the trigram path) and 5% strangers.

## The Floor link

Frames of a big-endian `u32` length and a JSON message, both ways on one Unix socket:

```
floord → backend  {"op":"trigger","id":1,"kind":"mqtt","topic":"sac/dev-1/events","body":{…}}
backend → floord  {"op":"ack","id":1,"ok":true,"error":null}
backend → floord  {"op":"call","id":7,"svc":"devices","method":"command","args":{…}}
floord → backend  {"op":"reply","id":7,"ok":true,"value":{…}}
```

## What the benchmark does

For each backend, after `f0-sim reset`:

1. starts it (process: spawn → link connected → `/health` answers; wasm: compile and link);
2. one first request, then 2 s idle: memory (RSS, peak RSS, PSS from `/proc`);
3. the history page: 2 s warm-up, then 16 gateway connections for 10 s;
4. the gate event: 4,000 events, 8 in flight;
5. a deploy under load: 8 connections and 4 events in flight for 6 s; at 2 s the next version
   starts, the router switches to it and the old one gets `SIGTERM` (it finishes what it has).
   Lost requests and events are counted.

CPU per request and per event is counted for the backend and for everything (harness and
backend together, since the wasm backend lives in the harness).

Every backend gets a 4-connection database pool, so the history page is limited by Postgres for
all three; CPU per request shows the difference that latency hides.

## Running it

On Linux (here WSL Ubuntu), with Floor's dev Postgres and a project-style database:

```bash
docker exec floor-postgres-1 psql -U floor -d postgres -c "create role f0_app login password 'f0_app'"
docker exec floor-postgres-1 psql -U floor -d postgres -c "create database f0_spike owner f0_app"
docker exec floor-postgres-1 psql -U floor -d f0_spike -c "create extension pg_trgm"
./run.sh            # or: ./run.sh native | bun | wasm | wasm-pooling | wasm-precompiled
```

Build output goes to `$HOME/f0-target` and `$HOME/f0-wasm-target`, not the repository's disk.
Results are written to `results/<backend>.json`.
