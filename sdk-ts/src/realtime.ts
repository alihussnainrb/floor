import { errorFrom, type Transport } from './http.js'
import type { RealtimeMessage } from './types.js'

export interface SubscribeOptions {
  onMessage: (m: RealtimeMessage) => void
  /** Connected (again): `channels` is how many patterns Floor accepted. */
  onReady?: (channels: number) => void
  /** A dropped connection (it reconnects) or a refusal (it stops: bad token, no access). */
  onError?: (e: unknown, willRetry: boolean) => void
}

export interface Subscription {
  close(): void
  /** Resolves when the subscription stops for good (closed, or refused). */
  readonly done: Promise<void>
}

/** No bytes (not even Floor's 15 s keep-alive) for this long and the connection is dead. */
export const IDLE_MS = 45_000

/** Split an SSE stream into its `data:` payloads; `onChunk` hears every chunk read. */
export async function* sseData(body: ReadableStream<Uint8Array>, onChunk?: () => void): AsyncGenerator<string> {
  const reader = body.getReader()
  const dec = new TextDecoder()
  let buf = ''
  let data: string[] = []
  try {
    for (;;) {
      const { value, done } = await reader.read()
      if (done) return
      onChunk?.()
      buf += dec.decode(value, { stream: true })
      let nl: number
      while ((nl = buf.indexOf('\n')) >= 0) {
        const line = buf.slice(0, nl).replace(/\r$/, '')
        buf = buf.slice(nl + 1)
        if (line === '') {
          if (data.length) yield data.join('\n')
          data = []
        } else if (line.startsWith('data:')) {
          data.push(line.slice(5).replace(/^ /, ''))
        }
        // comments (`:`), `event:`, `id:` and `retry:` lines carry nothing we need
      }
    }
  } finally {
    reader.releaseLock()
  }
}

export function subscribe(
  http: Transport,
  path: string,
  channels: string[],
  o: SubscribeOptions,
): Subscription {
  const stop = new AbortController()
  const done = (async () => {
    let backoff = 1000
    // A 401 right after the token was read may just be expiry: read it again once.
    let retried401 = false
    while (!stop.signal.aborted) {
      // Each connection has its own abort, so a silent (half-open) one can be dropped.
      const conn = new AbortController()
      const onStop = () => conn.abort()
      stop.signal.addEventListener('abort', onStop)
      let idle: ReturnType<typeof setTimeout> | undefined
      const alive = () => {
        clearTimeout(idle)
        idle = setTimeout(() => conn.abort(new Error(`nothing from Floor for ${IDLE_MS / 1000} s`)), IDLE_MS)
      }
      try {
        const token = await http.bearer()
        alive()
        const res = await http.fetch(http.href(path, { channels: channels.join(',') }), {
          headers: { accept: 'text/event-stream', ...(token ? { authorization: `Bearer ${token}` } : {}) },
          signal: conn.signal,
        })
        if (!res.ok) {
          const err = await errorFrom(res)
          if (err.status === 401 && !retried401) {
            retried401 = true
            o.onError?.(err, true)
            continue
          }
          // A refusal won't change on retry; an outage may.
          const retry = err.retryable
          o.onError?.(err, retry)
          if (!retry) return
        } else if (res.body) {
          backoff = 1000
          retried401 = false
          for await (const raw of sseData(res.body, alive)) {
            let m: RealtimeMessage
            try {
              m = JSON.parse(raw) as RealtimeMessage
            } catch {
              continue
            }
            if (m.channel === '_ready') {
              o.onReady?.((m.data as { channels?: number })?.channels ?? channels.length)
            } else {
              o.onMessage(m)
            }
          }
          // The stream ended: Floor restarted, or the token stopped working (it checks every
          // minute). Reconnect: a token source hands out a fresh one.
          o.onError?.(new Error('the realtime stream ended'), true)
        }
      } catch (e) {
        if (stop.signal.aborted) return
        o.onError?.(conn.signal.aborted && conn.signal.reason ? conn.signal.reason : e, true)
      } finally {
        clearTimeout(idle)
        stop.signal.removeEventListener('abort', onStop)
        // However this connection ended (a handler that threw included), let it go.
        conn.abort()
      }
      // Waiting to reconnect ends early on close().
      await new Promise<void>((r) => {
        const t = setTimeout(done, backoff + Math.random() * 500)
        function done() {
          clearTimeout(t)
          stop.signal.removeEventListener('abort', done)
          r()
        }
        stop.signal.addEventListener('abort', done)
      })
      backoff = Math.min(backoff * 2, 30_000)
    }
  })()
  return { close: () => stop.abort(), done }
}
