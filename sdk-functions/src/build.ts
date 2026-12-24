// The build: files → an entry module, one bundle and the manifest floord reads at deploy.
//
//   api/visits/[id].ts   →  /api/visits/{id}     (index.ts is its folder; [...rest] the rest)
//   on/mqtt/events.ts    →  event "mqtt.events"
//   jobs/prune.ts        →  event "prune"
//
// Files and folders starting with _ are skipped (helpers), and so are tests and .d.ts files.

import { existsSync, mkdirSync, readdirSync, statSync, writeFileSync } from 'node:fs'
import { join, relative, resolve } from 'node:path'
import type { FloorApp } from './app.js'

const EXT = /\.(ts|tsx|js|mjs)$/
const SKIP = /(\.d\.ts|\.test\.[a-z]+|\.spec\.[a-z]+)$/

function walk(dir: string): string[] {
  if (!existsSync(dir)) return []
  const out: string[] = []
  for (const name of readdirSync(dir).sort()) {
    if (name.startsWith('_') || name.startsWith('.')) continue
    const p = join(dir, name)
    if (statSync(p).isDirectory()) out.push(...walk(p))
    else if (EXT.test(name) && !SKIP.test(name)) out.push(p)
  }
  return out
}

const SEGMENT = /^(\[\.\.\.[a-zA-Z_][a-zA-Z0-9_]*\]|\[[a-zA-Z_][a-zA-Z0-9_]*\]|[a-z0-9][a-z0-9._-]*)$/

/** `api/visits/[id].ts` → `/api/visits/{id}`. */
export function routePath(file: string): string {
  const parts = file.replace(EXT, '').split('/')
  if (parts.at(-1) === 'index') parts.pop()
  const out = parts.map((p, i) => {
    if (!SEGMENT.test(p)) throw new Error(`${file}: "${p}" is not a path segment (lowercase, digits, . _ -, [param] or [...rest])`)
    if (p.startsWith('[...')) {
      if (i !== parts.length - 1) throw new Error(`${file}: [...rest] must be last`)
      return `{*${p.slice(4, -1)}}`
    }
    if (p.startsWith('[')) return `{${p.slice(1, -1)}}`
    return p
  })
  return `/${out.join('/')}`
}

/** `on/mqtt/events.ts` → `mqtt.events`. */
export function eventName(rel: string): string {
  const name = rel.replace(EXT, '').split('/').join('.')
  if (!/^[a-z0-9][a-z0-9._-]{0,127}$/.test(name)) throw new Error(`${rel}: event file names are lowercase letters, digits, . _ -`)
  return name
}

export interface Scan {
  routes: { file: string; path: string }[]
  events: { file: string; name: string }[]
  permissions?: string
  channels?: string
}

export function scan(root: string): Scan {
  const rel = (p: string) => relative(root, p).split('\\').join('/')
  const routes = walk(join(root, 'api')).map((p) => ({ file: rel(p), path: routePath(rel(p)) }))
  const events: Scan['events'] = []
  const names = new Map<string, string>()
  for (const base of ['on', 'jobs']) {
    for (const p of walk(join(root, base))) {
      const file = rel(p)
      const name = eventName(relative(join(root, base), p).split('\\').join('/'))
      const other = names.get(name)
      if (other) throw new Error(`${file} and ${other} would both be the event "${name}": rename one`)
      names.set(name, file)
      events.push({ file, name })
    }
  }
  const one = (n: string) => ['ts', 'js'].map((x) => `${n}.${x}`).find((f) => existsSync(join(root, f)))
  return { routes, events, permissions: one('permissions'), channels: one('channels') }
}

/** The entry module's source: imports every file and builds the app. */
export function entrySource(s: Scan, o: { runtime?: string; from?: string } = {}): string {
  const rt = o.runtime ?? '@usefloor/functions'
  const from = o.from ?? '..'
  const q = (f: string) => JSON.stringify(`${from}/${f}`)
  const lines = [
    '// Written by the Floor build from api/, on/ and jobs/. Do not edit.',
    `import { createApp, serve, fromFiles } from ${JSON.stringify(rt)}`,
  ]
  s.routes.forEach((r, i) => lines.push(`import * as r${i} from ${q(r.file)}`))
  s.events.forEach((e, i) => lines.push(`import * as e${i} from ${q(e.file)}`))
  if (s.permissions) lines.push(`import * as permissions from ${q(s.permissions)}`)
  if (s.channels) lines.push(`import * as channels from ${q(s.channels)}`)
  lines.push(
    // Not a default export: Bun serves any default export with a `fetch`, on a port of its own.
    'export const app = createApp(fromFiles({',
    `  routes: [${s.routes.map((r, i) => `{ file: ${JSON.stringify(r.file)}, path: ${JSON.stringify(r.path)}, mod: r${i} }`).join(', ')}],`,
    `  events: [${s.events.map((e, i) => `{ file: ${JSON.stringify(e.file)}, name: ${JSON.stringify(e.name)}, mod: e${i} }`).join(', ')}],`,
    s.permissions ? '  permissions,' : '',
    s.channels ? '  channels,' : '',
    '}))',
    'if (import.meta.main) serve(app)',
    '',
  )
  return lines.filter((l) => l !== '').join('\n') + '\n'
}

/**
 * Builds a project: writes `.floor/entry.ts`, bundles it into `dist/server.js` and writes
 * `.floor/manifest.json`. Fails with the file's name for a route without access, two handlers on
 * one path, an event handler in api/, and the like.
 */
export async function build(rootDir: string, o: { runtime?: string; minify?: boolean } = {}) {
  const root = resolve(rootDir)
  const s = scan(root)
  if (s.routes.length === 0 && s.events.length === 0) throw new Error(`${root}: no api/, on/ or jobs/ files to build`)
  mkdirSync(join(root, '.floor'), { recursive: true })
  const entry = join(root, '.floor', 'entry.ts')
  writeFileSync(entry, entrySource(s, { runtime: o.runtime }))

  // Importing it checks every file (access on each route, no clashes) before anything is bundled.
  const mod = (await import(`${entry}?t=${Date.now()}`)) as { app: FloorApp }
  const manifest = mod.app.manifest('dist/server.js')

  const out = await Bun.build({
    entrypoints: [entry],
    outdir: join(root, 'dist'),
    naming: 'server.js',
    target: 'bun',
    minify: o.minify ?? true,
    sourcemap: 'linked',
  })
  if (!out.success) throw new Error(`bundling failed:\n${out.logs.map(String).join('\n')}`)
  writeFileSync(join(root, '.floor', 'manifest.json'), JSON.stringify(manifest, null, 2) + '\n')
  return { manifest, scan: s, outputs: out.outputs.map((x) => x.path) }
}
