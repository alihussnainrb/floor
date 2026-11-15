// F0 spike: SAC's two paths on Bun with postgres.js (as SAC runs today), behind the same
// floord stand-in: HTTP on F0_HTTP_SOCK, the Floor link on F0_LINK_SOCK. Same SQL as the
// native and wasm backends.
import postgres from "postgres";

const LIST = `select v.id, v.status, v.plate,
  (extract(epoch from v.entry_at) * 1000)::int8 as entry_ms,
  (extract(epoch from v.exit_at) * 1000)::int8 as exit_ms,
  (extract(epoch from v.seen_at) * 1000)::int8 as seen_ms,
  ve.plate as vehicle, p.name as name, p.phone as phone, p.kind as kind,
  li.name as lane_in, g.name as gate
from visits v
left join vehicles ve on ve.id = v.vehicle_id
left join persons p on p.id = v.person_id
left join lanes li on li.id = v.lane_in
left join gates g on g.id = li.gate_id
where v.organization_id = $1 and ($2::int8 is null or v.id < $2::int8)
order by v.id desc
limit $3`;
const COUNT = "select count(*)::int8 as total from visits where organization_id = $1";
const SEEN = "select action, visit_id from edge_events where event_id = $1";
const LANE = `select l.id::int8 as id, l.direction, l.device, g.organization_id::int8 as organization_id
from lanes l join gates g on g.id = l.gate_id where l.id = $1`;
const LOCK = "select pg_advisory_xact_lock($1)";
const EXACT = `select id::int8 as id, person_id::int8 as person_id, allowed from vehicles
where organization_id = $1 and plate_loose = $2 limit 1`;
const FUZZY = `select id::int8 as id, person_id::int8 as person_id, allowed from vehicles
where organization_id = $1 and plate_loose % $2 order by similarity(plate_loose, $2) desc limit 1`;
const ENTER = `insert into visits (organization_id, vehicle_id, person_id, plate, lane_in, entry_at, seen_at, status)
values ($1, $2, $3, $4, $5, now(), now(), 'inside') returning id`;
const LEAVE = `update visits set exit_at = now(), lane_out = $2, seen_at = now(), status = 'done'
where id = (select id from visits where vehicle_id = $1 and exit_at is null order by id desc limit 1) returning id`;
const EXIT_ONLY = `insert into visits (organization_id, vehicle_id, person_id, plate, lane_out, exit_at, seen_at, status)
values ($1, $2, $3, $4, $5, now(), now(), 'exit_only') returning id`;
const LOG = "insert into edge_events (event_id, lane_id, plate, conf, action, visit_id) values ($1, $2, $3, $4, $5, $6)";

const sql = postgres(process.env.DATABASE_URL!, {
  max: Number(process.env.F0_POOL ?? 4),
  // int8 as JS numbers, as SAC's Drizzle setup reads them.
  types: { bigint: { to: 20, from: [20], serialize: (x: number) => String(x), parse: (x: string) => Number(x) } },
});

// ---------------------------------------------------------------- the Floor link
let nextId = 1;
const pending = new Map<number, { resolve: (v: unknown) => void; reject: (e: Error) => void }>();
let busy = 0;
let buf = Buffer.alloc(0);

const link = await Bun.connect({
  unix: process.env.F0_LINK_SOCK!,
  socket: {
    data(_s, chunk) {
      buf = Buffer.concat([buf, chunk]);
      while (buf.length >= 4) {
        const len = buf.readUInt32BE(0);
        if (buf.length < 4 + len) break;
        const msg = JSON.parse(buf.subarray(4, 4 + len).toString());
        buf = buf.subarray(4 + len);
        if (msg.op === "trigger") {
          busy++;
          onEvent(msg.body)
            .then(() => send({ op: "ack", id: msg.id, ok: true, error: null }))
            .catch((e) => send({ op: "ack", id: msg.id, ok: false, error: String(e?.message ?? e) }))
            .finally(() => busy--);
        } else if (msg.op === "reply") {
          const p = pending.get(msg.id);
          pending.delete(msg.id);
          if (p) msg.ok ? p.resolve(msg.value) : p.reject(new Error(msg.error));
        }
      }
    },
  },
});

function send(msg: unknown) {
  const body = Buffer.from(JSON.stringify(msg));
  const head = Buffer.alloc(4);
  head.writeUInt32BE(body.length);
  link.write(Buffer.concat([head, body]));
}

function call(svc: string, method: string, args: unknown): Promise<unknown> {
  const id = nextId++;
  return new Promise((resolve, reject) => {
    pending.set(id, { resolve, reject });
    send({ op: "call", id, svc, method, args });
  });
}

// ---------------------------------------------------------------- the two paths
async function list(org: number, before: number | null, limit: number) {
  const items = await sql.unsafe(LIST, [org, before, limit]);
  const [{ total }] = await sql.unsafe(COUNT, [org]);
  const next = items.length ? items[items.length - 1].id : null;
  return { items, total, next };
}

async function onEvent(e: { event_id: string; lane_id: number; device: string; plate: string; conf: number }) {
  if ((await sql.unsafe(SEEN, [e.event_id])).length) return;
  const [lane] = await sql.unsafe(LANE, [e.lane_id]);
  if (!lane) throw new Error("unknown lane");
  if (lane.device !== e.device) throw new Error("lane is not configured for this device");
  const loose = e.plate.replace(/[^a-z0-9]/gi, "").toUpperCase();

  const r = await sql.begin(async (tx) => {
    await tx.unsafe(LOCK, [lane.id]);
    if ((await tx.unsafe(SEEN, [e.event_id])).length) return null;
    let [vehicle] = await tx.unsafe(EXACT, [lane.organization_id, loose]);
    if (!vehicle) [vehicle] = await tx.unsafe(FUZZY, [lane.organization_id, loose]);
    const vehicleId = vehicle?.id ?? null;
    const personId = vehicle?.person_id ?? null;
    let visitId: number;
    if (lane.direction === "in") {
      [{ id: visitId }] = await tx.unsafe(ENTER, [lane.organization_id, vehicleId, personId, e.plate, lane.id]);
    } else {
      const closed = vehicleId != null ? (await tx.unsafe(LEAVE, [vehicleId, lane.id]))[0] : undefined;
      visitId = closed ? closed.id : (await tx.unsafe(EXIT_ONLY, [lane.organization_id, vehicleId, personId, e.plate, lane.id]))[0].id;
    }
    const action = vehicle ? (vehicle.allowed ? "open" : "denied") : "stranger";
    await tx.unsafe(LOG, [e.event_id, lane.id, e.plate, e.conf, action, visitId]);
    return { action, visitId };
  });
  if (!r) return;
  if (r.action === "open") {
    await call("devices", "command", { device: lane.device, command: "open_gate", lane: lane.id, event_id: e.event_id });
  }
  await call("realtime", "publish", { channel: "app:lanes", data: { lane: lane.id, visit: r.visitId, plate: e.plate, action: r.action } });
}

// ---------------------------------------------------------------- HTTP
const server = Bun.serve({
  unix: process.env.F0_HTTP_SOCK!,
  async fetch(req) {
    const url = new URL(req.url, "http://backend");
    if (url.pathname === "/health") return new Response("ok");
    if (url.pathname === "/api/visits") {
      const org = Number(req.headers.get("x-floor-org") ?? 0);
      const limit = Math.min(200, Math.max(1, Number(url.searchParams.get("limit") ?? 50)));
      const b = url.searchParams.get("before");
      try {
        return Response.json(await list(org, b ? Number(b) : null, limit));
      } catch (e) {
        return new Response(String(e), { status: 500 });
      }
    }
    return new Response("not found", { status: 404 });
  },
});

process.on("SIGTERM", async () => {
  // Stop taking connections, finish what's in flight, then go.
  await server.stop();
  while (busy > 0) await Bun.sleep(10);
  await sql.end({ timeout: 5 });
  process.exit(0);
});
