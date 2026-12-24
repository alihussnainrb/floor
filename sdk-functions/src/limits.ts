/** `"20mb"`, `"512kb"`, `"1gb"` or bytes, within 1 KB and 1 GB. */
export function parseSize(v: string | number, where: string): number {
  let n: number
  if (typeof v === 'number') n = v
  else {
    const m = /^\s*(\d+(?:\.\d+)?)\s*(b|kb|mb|gb)?\s*$/i.exec(v)
    if (!m) throw new Error(`${where}: body = "${v}" is not a size like "20mb"`)
    const mult = { b: 1, kb: 1024, mb: 1024 ** 2, gb: 1024 ** 3 }[(m[2] ?? 'b').toLowerCase() as 'b']
    n = Math.round(Number(m[1]) * mult)
  }
  if (n < 1024 || n > 1024 ** 3) throw new Error(`${where}: body must be between 1kb and 1gb`)
  return n
}

/** `"30s"`, `"2m"`, `"500ms"`, `"1h"` or milliseconds. */
export function parseDuration(v: string | number, where: string, min = 1000, max = 30 * 60_000): number {
  let n: number
  if (typeof v === 'number') n = v
  else {
    const m = /^\s*(\d+(?:\.\d+)?)\s*(ms|s|m|h)\s*$/i.exec(v)
    if (!m) throw new Error(`${where}: "${v}" is not a duration like "30s" or "2m"`)
    const mult = { ms: 1, s: 1000, m: 60_000, h: 3_600_000 }[m[2]!.toLowerCase() as 'ms']
    n = Math.round(Number(m[1]) * mult)
  }
  if (n < min || n > max) throw new Error(`${where}: must be between ${min} ms and ${max} ms`)
  return n
}

export const DEFAULT_BODY = 1024 * 1024
export const DEFAULT_TIMEOUT = 60_000
