# Gate: a project of functions

A parking gate. A camera's device publishes each plate it reads on `<device>/events`; the gate
decides, writes the visit, opens the barrier, shows it on the dashboards and mails a receipt.
The same product as [the Rust backend](../../backends/gate), as functions
([docs/functions.md](../../../docs/functions.md)).

| File | What starts it |
|---|---|
| `on/mqtt/events.ts` | a plate read, over MQTT |
| `jobs/receipts.ts` | a job on the `receipts` queue |
| `jobs/prune.ts` | every night at 03:15, Karachi time |
| `api/visits/index.ts`, `api/visits/[id].ts` | a request from the dashboard |
| `api/gates/[lane]/open.ts` | a guard's "Open" button |

```bash
(cd ../../../sdk-functions && bun install && bun run build)   # until the package is published
bun install
bun run build     # dist/server.js and .floor/manifest.json
```

floord's end-to-end test runs this build (`crates/functions/tests/real.rs`): in a gVisor sandbox,
with a real database, MQTT messages in and realtime out.
