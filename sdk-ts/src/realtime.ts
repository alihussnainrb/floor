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

/** Split an SSE stream into its `data:` payloads. */
export async function* sseData(body: ReadableStream<Uint8Array>): AsyncGenerator<string> {
  const reader = body.getReader()
  const dec = new TextDecoder()
  let buf = ''
  let data: string[] = []
  try {
    for (;;) {
      const { value, done } = await reader.read()
      if (done) return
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
    while (!stop.signal.aborted) {
      try {
        const token = await http.bearer()
        const res = await http.fetch(http.href(path, { channels: channels.join(',') }), {
          headers: { accept: 'text/event-stream', ...(token ? { authorization: `Bearer ${token}` } : {}) },
          signal: stop.signal,
        })
        if (!res.ok) {
          const err = await errorFrom(res)
          // A refusal won't change on retry; an outage may.
          const retry = err.retryable
          o.onError?.(err, retry)
          if (!retry) return
        } else if (res.body) {
          backoff = 1000
          for await (const raw of sseData(res.body)) {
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
        o.onError?.(e, true)
      }
      await new Promise((r) => setTimeout(r, backoff + Math.random() * 500))
      backoff = Math.min(backoff * 2, 30_000)
    }
  })()
  return { close: () => stop.abort(), done }
}
