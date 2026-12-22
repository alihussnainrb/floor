# Framework v2: functions (plan and status)

Plan doc: [Floor framework v2: functions](https://claude.ai/artifact/MJJkuMGnLWRoBo6Gmwbj9c).
Architecture: [Floor cloud architecture v2.5](https://claude.ai/artifact/LbHLxU9i9ELn9YgfhFxLj7).
Linear: milestone "Functions and framework v2", parent YAR-176. Contract: [functions.md](functions.md).

## Decisions

- Customer code is stateless functions: TypeScript on Hono (`@usefloor/functions`, `sdk-functions/`)
  and Rust (`usefloor` 0.7). No long-running customer backends.
- They run as real processes (Bun, or a native Rust binary) in **one gVisor sandbox per project
  environment**, started by the first request or event and stopped after a quiet period (default
  60 s). workerd is only a possible later, cheaper tier for small TypeScript handlers. (An earlier
  brief said "workerd pool"; that was a slip, not Ali's choice.)
- Every event (MQTT, batches, device events, jobs, cron, project events) is a signed
  `POST /_floor/events/<name>`; the signature covers the id, handler, type, attempt and body.
  2xx acks; 429/5xx retry; anything else rejects.
- Floor's services are reached through a per-sandbox bindings socket. The socket is the
  identity, so there is no token.
- Callers' tokens are checked offline against `FLOOR_JWKS`, with no `VerifyUser` round trip.
- Rust 0.7 keeps link mode beside functions mode. 0.8 drops link mode once Floor's own backends
  have moved.
- Edge device SDKs are a separate piece of work, with their own thread.

## Status (2026-12-21)

| Issue | What | State |
|---|---|---|
| YAR-177 | Protocol spec, `docs/functions.md` | done in PR #19 |
| YAR-178 | `@usefloor/functions` (routes, access, events, cx, build, manifest, `testApp`) | done and reviewed in PR #19; left: `floor.toml` `[functions]` parsing, sub-minute guard, publish to npm |
| YAR-179 | Rust 0.7 functions mode | not started |
| YAR-180 | Engine: deliver triggers as signed HTTP | done in PR #19 (`crates/engine/src/functions`: `manifest`, `queue`, `deliver`) |
| YAR-181 | Bindings socket in floord | done in PR #19 (`crates/engine/src/functions/bindings.rs`) |
| YAR-182 | `Runner::Gvisor`, on demand, idle stop | next |
| YAR-183 | Deploys: bundles carry the manifest; CI action | not started |
| YAR-184 | CLI: `floor new --ts`, `build`, `dev` | not started (`floor-functions build/start` stands in) |
| YAR-185 | cgroup metering (blocks YAR-174) | not started |
| YAR-186 | Console Functions page | needs a design pass |
| YAR-187 | Move the gate example and Floor's backends | not started |

## Next steps, in order

1. Review and merge PR #19.
2. YAR-182: who starts instances (the engine's `Instances` trait). Start with plain processes, so
   that a bundle works end to end, then add runsc. floord must activate each project's live
   functions before the engine takes links: syncing cron entries removes the ones nobody declares.
3. YAR-183: a deploy turns a bundle with a manifest into a `Version` and calls
   `activate_functions`.
4. YAR-179, in parallel: swap the transport under `floor::run` and keep the attributes as they are.

## Learnings

- **An instance that can't start must not cost an event its tries.** Otherwise a bad deploy or a
  full server loses every event that arrives meanwhile. The engine tells "never reached the
  function" (`Unreachable`, a failed start) from "the function failed".
- Bun closes connections that are quiet for 10 s, on Unix sockets too, although its types leave
  `idleTimeout` out for them. A handler that takes 12 s was cut off until we set it to 0.
- Bun serves any module whose default export has a `fetch`, on port 3000. The bundle's entry must
  not have such a default export.
- Putting a cron entry again used to move its next run to after now, so a run that fell due during
  a deploy never happened. `cron::put` now keeps the coming run when the schedule is unchanged.

- Bun's `fetch(url, { unix })` and `Bun.serve({ unix })` make the socket design simple on the
  TypeScript side. `sdk-functions/test/build.test.ts` runs the built bundle against a stand-in
  bindings socket. Reuse that harness for floord's integration tests.
- A device's organization isn't in its token. The framework looks it up through the bindings
  (`GET /v1/devices/{id}`) and caches it for 60 s. For events, the engine puts `org` in the
  body.
- Hono's `*` loses the `[...rest]` parameter name. Handlers read `c.req.path` for now.
- F0 numbers (`docs/framework-f0.md`) were measured without gVisor. Re-run them in a sandbox
  under YAR-187 before pricing function CPU.
