// floor:app, what a TypeScript handler imports. Each call goes to the backend's Rust side
// (one op, JSON both ways), so `db.query` runs on the backend's sqlx pool and `publish` on its
// Floor link. See docs/framework.md, "TypeScript handlers".

const ops = globalThis.Deno.core.ops;

/** An error with an HTTP status: `throw new HttpError(404, "no such report")`. */
export class HttpError extends Error {
  constructor(status, message) {
    super(message);
    this.status = status;
  }
}

/** A handler and who may call it: `export const GET = route({ can: "reports:read" }, async (cx, req) => …)`. */
export function route(spec, handler) {
  return { spec, handler };
}

/** A response with its own status: `return status(201, created)`. */
export function status(code, body) {
  return { __floorStatus: code, body };
}

async function call(cx, kind, args) {
  const r = JSON.parse(await ops.op_floor_call(JSON.stringify({ cx, kind, args })));
  if (r.error !== undefined) throw new HttpError(r.status ?? 500, r.error);
  return r.value;
}

function context(id, user) {
  const db = {
    /** Rows as objects; `$1`, `$2`, … are the parameters. */
    query: (sql, ...params) => call(id, "db.query", { sql, params }),
    /** The first row, or null. */
    one: async (sql, ...params) => (await call(id, "db.query", { sql, params }))[0] ?? null,
    /** How many rows a statement changed. */
    execute: (sql, ...params) => call(id, "db.execute", { sql, params }),
  };
  return {
    user,
    db,
    publish: (channel, message) => call(id, "publish", { channel, message }),
    kv: {
      get: (key) => call(id, "kv.get", { key }),
      set: (key, value, ttlSecs) => call(id, "kv.set", { key, value, ttl_secs: ttlSecs ?? null }),
      delete: (key) => call(id, "kv.delete", { key }),
    },
    can: (permission) => call(id, "can", { permission }),
  };
}

/** Runs the backend's TypeScript routes: `{ "GET /api/x": route(…) }`. The generated entry calls it. */
export async function serve(routes) {
  for (;;) {
    const job = JSON.parse(await ops.op_floor_next());
    (async () => {
      let res;
      try {
        const r = routes[job.key];
        if (!r) throw new HttpError(404, `no TypeScript route ${job.key}`);
        const cx = context(job.cx, job.user);
        const out = await r.handler(cx, {
          method: job.method,
          path: job.path,
          query: job.query,
          params: job.params,
          headers: job.headers,
          body: job.body,
        });
        if (out && typeof out === "object" && "__floorStatus" in out) {
          res = { status: out.__floorStatus, json: out.body ?? null };
        } else if (out === undefined) {
          res = { status: 204, json: null };
        } else {
          res = { status: 200, json: out };
        }
      } catch (e) {
        const status = typeof e?.status === "number" ? e.status : 500;
        res = { status, error: status >= 500 ? `${e?.stack ?? e}` : String(e?.message ?? e) };
      }
      ops.op_floor_respond(JSON.stringify({ id: job.id, ...res }));
    })();
  }
}
