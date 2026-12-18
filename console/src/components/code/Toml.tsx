import type * as React from 'react'

/** A light TOML highlighter for type and rule files: tables, strings, numbers, comments. */
export function Toml({ source }: { source: string }) {
  return (
    <>
      {source.split('\n').map((line, i) => {
        const t = line.trim()
        let el: React.ReactNode
        if (t.startsWith('#')) el = <span className="text-faint">{line}</span>
        else if (/^\[.*\]$/.test(t)) el = <span className="text-violet">{line}</span>
        else {
          const parts = line.split(/("(?:[^"\\]|\\.)*"|-?\b\d+(?:\.\d+)?\b)/)
          el = parts.map((p, k) =>
            k % 2 === 0 ? p : p.startsWith('"') ? <span key={k} className="text-success">{p}</span> : <span key={k} className="text-warning">{p}</span>,
          )
        }
        return (
          <span key={i}>
            {el}
            {'\n'}
          </span>
        )
      })}
    </>
  )
}
