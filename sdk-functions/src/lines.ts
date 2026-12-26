import { AsyncLocalStorage } from 'node:async_hooks'
import { format } from 'node:util'

/** Floor names each call in this header. */
const HEADER = 'x-floor-call'
const ID = /^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$/

const calls = new AsyncLocalStorage<string>()

/** Runs `f` as part of the call `req` is: what it prints with `console` is kept with that call. */
export function during<T>(req: Request, f: () => T): T {
  const id = req.headers.get(HEADER)
  return id && ID.test(id) ? calls.run(id, f) : f()
}

const LEVELS = { log: 'info', info: 'info', debug: 'debug', warn: 'warn', error: 'error' } as const

/** What `console` would print, as one text. */
function text(args: unknown[]): string {
  if (typeof args[0] === 'string' && args.length > 1 && args[0].includes('%')) {
    return format(...(args as [string, ...unknown[]]))
  }
  return args.map((a) => (typeof a === 'string' ? a : Bun.inspect(a))).join(' ')
}

/**
 * Has `console` say which call a line is from: Floor takes `\x1e<call> <level>\x1e` off again and
 * keeps the line with that call. Lines from outside a call stay as they are.
 */
export function markLines(to: Pick<Console, keyof typeof LEVELS> = console): void {
  for (const [name, level] of Object.entries(LEVELS) as [keyof typeof LEVELS, string][]) {
    const print = to[name].bind(to)
    to[name] = (...args: unknown[]) => {
      const call = calls.getStore()
      if (!call) return print(...args)
      const mark = `\x1e${call} ${level}\x1e`
      print(mark + text(args).replaceAll('\n', `\n${mark}`))
    }
  }
}
