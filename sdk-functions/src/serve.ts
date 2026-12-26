import type { FloorApp } from './app.js'
import { markLines } from './lines.js'

/** How long a stopping instance has to finish what it's doing (Floor sends SIGKILL after). */
const DRAIN_MS = 10_000

/**
 * Serves the app where Floor says: `FLOOR_LISTEN` is `unix:/run/floor/fn.sock` in a sandbox,
 * `127.0.0.1:7800` (or a port) locally. On SIGTERM it stops taking new requests, finishes the
 * ones it has and exits; an event it didn't answer is delivered again.
 */
export function serve(app: FloorApp, o: { listen?: string } = {}) {
  const listen = o.listen ?? process.env.FLOOR_LISTEN ?? process.env.PORT ?? '127.0.0.1:7800'
  const fetch = (req: Request) => app.fetch(req)
  markLines()
  // Bun closes a connection after 10 quiet seconds by default, a handler that's still working
  // included. Here routes have their own time, and Floor's gateway and engine keep theirs.
  const common = { fetch, idleTimeout: 0, maxRequestBodySize: app.maxBody }
  let server: ReturnType<typeof Bun.serve>
  if (listen.startsWith('unix:')) {
    // Bun takes idleTimeout on a Unix socket too; only its types leave it out.
    server = Bun.serve({ unix: listen.slice(5), ...common } as unknown as Parameters<typeof Bun.serve>[0])
  } else {
    const i = listen.lastIndexOf(':')
    const hostname = i > 0 ? listen.slice(0, i) : '127.0.0.1'
    const port = Number(i >= 0 ? listen.slice(i + 1) : listen)
    if (!Number.isInteger(port)) throw new Error(`FLOOR_LISTEN = "${listen}": unix:<path>, <host>:<port> or <port>`)
    server = Bun.serve({ hostname, port, ...common })
  }
  const stop = async () => {
    const forced = setTimeout(() => process.exit(0), DRAIN_MS)
    await server.stop(false)
    clearTimeout(forced)
    process.exit(0)
  }
  process.once('SIGTERM', stop)
  process.once('SIGINT', stop)
  console.log(`[floor] serving on ${listen}`)
  return server
}
