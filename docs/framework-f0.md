# Framework F0: native vs wasm vs Bun, measured

Phase F0 of [the framework plan](framework-plan.md), run 2026-11-16. Code and raw results:
[`spikes/f0/`](../spikes/f0/README.md).

**Result: native processes run by floord stay the default.** A native backend uses about 3 MB
idle and 8 MB under load, against 56 and 125 MB on Bun. Its gate events are about a third
faster than Bun's at both p50 and p99. It starts in about 12 ms and swapped versions under load
without losing a request or an event. Wasm, once precompiled, matched native on latency and
was cheaper on the event path, but used more memory and about 30% more CPU on the history page.
It also needs a typed SQL interface written for it. The plan holds, with two changes to F1 noted
below.

## What was measured

SAC's two hottest paths, cut down but doing the same database work, built three ways with the
same SQL text, behind the same stand-in for floord (`f0-sim`):

- **History page**: a page of 50 visits joined with vehicles, people, lanes and gates, plus the
  total, through the gateway (token checked, caller's org passed on).
- **Gate event**: an MQTT trigger. Dedup, the lane, a transaction holding a per-lane advisory
  lock, the vehicle by plate (exact, then trigram), entry/exit pairing, the decision and the
  event row. Then `open_gate` and a realtime publish back to floord, and an ack. The clock runs
  from floord sending the trigger to floord receiving `open_gate`.

Backends:

- **native**: Rust (Tokio, hyper, sqlx), HTTP on a Unix socket, the Floor link on a second one.
- **bun**: Bun 1.3.14 with postgres.js, as SAC runs today, behind the same sockets.
- **wasm**: a component per request inside the host (as floord's runtime would run it), with SQL
  through a host interface. Three variants:
  - compiled when loaded;
  - with the pooling allocator;
  - precompiled at deploy (`wasm-precompiled`, with pooling).

Each gets a 4-connection database pool. Data is SAC's benchmark size: 25,000 visits, 8,000
vehicles and 5,000 people. Memory is PSS from `/proc` (shared pages split between the processes
that use them); for wasm, it's what loading the backend added to the host.

## Results

| | native | bun | wasm | wasm-pooling | wasm-precompiled |
|---|---|---|---|---|---|
| Ready after start (ms) | 11.8 | 89.6 | 32.0 | 35.6 | 1.8 |
| First request (ms) | 15.6 | 23.8 | 6.3 | 6.1 | 6.8 |
| Idle memory, PSS (MB) | **3.1** | 55.7 | 38.8 | 36.0 | 4.5 |
| After history load, PSS (MB) | **8.2** | 122.1 | 42.9 | 42.9 | 11.0 |
| After events, PSS (MB) | **8.4** | 125.1 | 43.6 | 50.3 | 19.2 |
| Peak RSS (MB) | **10.6** | 129.5 | 50.0 | 50.3 | 19.2 |
| History: requests/s | 1,080 | 974 | 961 | 985 | 979 |
| History: p50 / p99 (ms) | 14.6 / 18.5 | 16.1 / 21.5 | 16.5 / 20.1 | 16.1 / 19.2 | 16.0 / 23.4 |
| History: backend CPU per request (µs) | 548 | 704 | – | – | – |
| History: total CPU per request (µs) | **632** | 762 | 854 | 824 | 826 |
| Events/s | 785 | 534 | 811 | 750 | 808 |
| Event → `open_gate` p50 / p99 (ms) | 9.7 / 13.8 | 14.4 / 21.1 | 9.6 / 13.2 | 10.3 / 15.2 | 9.6 / 13.2 |
| Events: backend CPU per event (µs) | 870 | 1,378 | – | – | – |
| Events: total CPU per event (µs) | 1,138 | 1,618 | 1,043 | 1,065 | **990** |
| Swap: new version ready (ms) | 10.5 | 89.5 | 40.4 | 39.0 | 1.8 |
| Swap: requests / events lost | 0 / 0 | 0 / 0 | 0 / 0 | 0 / 0 | 0 / 0 |
| Errors in every phase | 0 | 0 | 0 | 0 | 0 |

"Total CPU" is the harness (floord's part and the load) plus the backend, which is the only fair
comparison with wasm, because a wasm backend runs inside the host. In the native and Bun runs,
the harness's share is about 85 µs per request and 270 µs per event.

## What it shows

1. **Memory: native is the smallest by a wide margin.** It used 3 MB idle and 8 MB under load,
   against 56 and 125 MB for Bun, about 15 times less. Even precompiled wasm added more to its
   host (4.5 MB idle, 19 MB under load) than a whole native process used. The plan's main
   argument for wasm, memory, doesn't hold. Five products with staging at ~10 MB each comes to
   ~100 MB, against the ~1–1.5 GB today's JS runtimes would use.
2. **The gate path: native and wasm are equal, Bun is behind.** Event → `open_gate` took 9.7 ms
   at p50 for native and 9.6 ms for wasm, against 14.4 ms for Bun; at p99, 13.8 and 13.2 against
   21.1 ms. Bun handled 33% fewer events per second, spending 1.6× the CPU of native per event.
3. **History page: limited by Postgres, so latency hides the difference.** All five sat at
   ~1,000 requests per second with the 4-connection pool, and native's p50 was only 9% below
   Bun's. CPU per request shows it: native 632 µs in total, Bun 762, wasm 824–854. Wasm costs
   about 30% more CPU than native here: JSON rows across the host boundary, then parsed again in
   the guest.
4. **The Floor link costs CPU.** Native's event path spent ~270 µs per event on the floord side
   of the link, and part of its own 870 µs, on JSON frames for the trigger, two calls and the
   ack. That's why wasm, with in-process calls, came out cheaper in total per event (990 against
   1,138 µs). A binary encoding (postcard) and batching the calls should close most of that gap
   (F1).
5. **Starting and swapping are cheap.** Native was ready 12 ms after starting and took 36 ms for
   a full swap under load (new ready, switched, old drained), with nothing lost. Bun needed
   90 ms to start. An idle environment woken by a request answers in about 30 ms, far under the
   300 ms gate.
6. **Wasm must be precompiled at deploy.** Compiling at load time (Cranelift) raised the host's
   memory by 36–39 MB and took 32 ms. Precompiled, it loaded in 1.8 ms and added 4.5 MB. Floor's
   runtime compiles each worker at boot today; it should store precompiled components.
7. **Wasm needs typed SQL parameters.** The first wasm run failed 38% of history requests. A JSON
   `null` bound as text poisoned a prepared statement that later received an integer. A real
   `sql` host interface has to carry parameter types. That's more host design that native
   doesn't need.

## The gates

| Gate (from the plan) | Result |
|---|---|
| Idle memory per backend ≤ 25 MB | **Met**: 3.1 MB PSS (8.4 MB under load) |
| ≤ 60 MB with TS handlers | Not measured: TS handlers come in F7 |
| p50 and p99 well below Bun's | **Met for the gate path** (−33% p50, −35% p99); history page −9% p50, −14% p99, limited by the 4-connection pool for both, with 17% less CPU per request |
| A deploy swap drops nothing | **Met**: 0 requests and 0 events lost, for native and Bun |
| An idle environment answers in < 300 ms | **Met**: ~12 ms to ready plus ~16 ms for the first request |
| A `floor dev` rebuild < 10 s | **Met for the spike crate**: 0.8 s incremental in the dev profile (19.9 s for a release build with LTO). A SAC-sized crate will take longer; F5 measures it |

## Caveats

- **This ran on a laptop, not on the Lightsail server.** WSL2 Ubuntu 26.04 on an Intel Core 5
  210H (12 threads), with Postgres in Docker on Windows reached through WSL's localhost
  forwarding, which adds to every query's latency. The server has 2 vCPUs, so absolute latencies
  and throughput will differ. Memory, CPU per request and the ratios between the backends
  should carry over. A run on the server needs your go-ahead, since it means putting test
  binaries and a database there.
- **The paths are cut down.** They do SAC's queries and locking but not all of its rules (plate
  rules, same-road gates, faces, cards, quotas). Each backend implements the same cut, so the
  comparison holds; SAC's real code will cost more in all three.
- **The harness is the load generator.** It shares the CPU with the backend. That's the same for
  every backend; CPU is reported per request so it can be separated out.
- **The link is JSON over a Unix socket**, the simplest version. The real one should be binary.

## What changes in the plan

- **F1 keeps native processes**, and adds:
  - a binary encoding for the Floor link (postcard), with calls batched where a handler makes
    several;
  - CPU per event as an F1 test.
- **Workers stay wasm, and floord stores precompiled components** (finding 6). That's a small
  change to `crates/runtime`, worth doing whenever workers are next touched.
- **No wasm backend mode for now.** Native matched or beat it everywhere except CPU on the event
  path, which the binary link should fix.

## Next

1. **Optional: the same run on the Lightsail server** for absolute numbers. It needs your OK.
2. **F1, the engine in floord.** It touches the gateway and the `floor-app@` code that the deploys
   rework is changing in the main checkout. So F1 should start once that work has landed on
   `main`, or be planned with it.
