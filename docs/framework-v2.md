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
  `POST /_floor/events/<name>`, using the webhook signature scheme. 2xx acks; 429/5xx retry;
  other 4xx reject.
- Floor's services are reached through a per-sandbox bindings socket. The socket is the
  identity, so there is no token.
- Callers' tokens are checked offline against `FLOOR_JWKS`, with no `VerifyUser` round trip.
- Rust 0.7 keeps link mode beside functions mode. 0.8 drops link mode once Floor's own backends
  have moved.
- Edge device SDKs are a separate piece of work, with their own thread.

## Status (2026-12-19)

| Issue | What | State |
|---|---|---|
| YAR-177 | Protocol spec, `docs/functions.md` | done in PR #19 |
| YAR-178 | `@usefloor/functions` (routes, access, events, cx, build, manifest, `testApp`) | mostly done in PR #19; left: `floor.toml` `[functions]` parsing, sub-minute guard, publish to npm |
| YAR-179 | Rust 0.7 functions mode | not started |
| YAR-180 | Engine: deliver triggers as signed HTTP | not started (next) |
| YAR-181 | Bindings socket in floord | not started (next) |
| YAR-182 | `Runner::Gvisor`, on demand, idle stop | not started |
| YAR-183 | Deploys: bundles carry the manifest; CI action | not started |
| YAR-184 | CLI: `floor new --ts`, `build`, `dev` | not started (`floor-functions build/start` stands in) |
| YAR-185 | cgroup metering (blocks YAR-174) | not started |
| YAR-186 | Console Functions page | needs a design pass |
| YAR-187 | Move the gate example and Floor's backends | not started |

## Next steps, in order

1. Review and merge PR #19.
2. YAR-180 + YAR-181 in `crates/engine`: reuse the link's queues, retries, in-flight tracking
   and `Services::call`, then add an HTTP delivery path and a bindings HTTP router. Test them
   against `sdk-functions` running the fixture app.
3. YAR-182: start with `Runner::Process` behind the same interface so 2 works end to end, then
   add runsc.
4. YAR-179, in parallel: swap the transport under `floor::run` and keep the attributes as they are.

## Learnings

- Bun's `fetch(url, { unix })` and `Bun.serve({ unix })` make the socket design simple on the
  TypeScript side. `sdk-functions/test/build.test.ts` runs the built bundle against a stand-in
  bindings socket. Reuse that harness for floord's integration tests.
- A device's organization isn't in its token. The framework looks it up through the bindings
  (`GET /v1/devices/{id}`) and caches it for 60 s. For events, the engine puts `org` in the
  body.
- Hono's `*` loses the `[...rest]` parameter name. Handlers read `c.req.path` for now.
- F0 numbers (`docs/framework-f0.md`) were measured without gVisor. Re-run them in a sandbox
  under YAR-187 before pricing function CPU.
