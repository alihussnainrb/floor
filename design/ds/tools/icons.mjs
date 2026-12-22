// Reads lucide-react's icon data (the console's icon set) and writes name -> inner SVG markup.
import { readFileSync, writeFileSync, existsSync } from 'node:fs'
const dir = '/home/user/floor/console/node_modules/lucide-react/dist/esm/icons/'
const names = process.argv.slice(2)
const out = {}
const missing = []
for (const n of names) {
  const f = dir + n + '.mjs'
  if (!existsSync(f)) { missing.push(n); continue }
  let mod = await import(f)
  if (!mod.__iconData) {
    const src = readFileSync(f, 'utf8')
    const m = /from '\.\/([a-z0-9-]+)\.mjs'/.exec(src)
    if (!m) { missing.push(n + '(alias?)'); continue }
    mod = await import(dir + m[1] + '.mjs')
  }
  const node = mod.__iconData.node
  out[n] = node.map(([tag, attrs]) => '<' + tag + Object.entries(attrs).filter(([k]) => k !== 'key').map(([k, v]) => ` ${k}="${v}"`).join('') + '/>').join('')
}
writeFileSync('/home/user/ds/tools/icons.json', JSON.stringify(out, null, 1))
console.log('wrote', Object.keys(out).length, 'missing:', missing.join(' '))
