import { useLayoutEffect, useRef, useState } from 'react'
import type * as React from 'react'

import { cn } from '@/lib/utils'

/** Copy each column's header text onto its cells, for the stacked layout's labels. */
function labelCells(table: HTMLTableElement) {
  // Visible header text only: a visually hidden "Action" header doesn't label its cells.
  const heads = [...table.querySelectorAll(':scope > thead > tr > th')].map((th) => {
    const copy = th.cloneNode(true) as HTMLElement
    for (const hidden of copy.querySelectorAll('.sr-only')) hidden.remove()
    return (copy.textContent ?? '').trim()
  })
  for (const row of table.querySelectorAll<HTMLTableRowElement>(':scope > tbody > tr')) {
    let col = 0
    for (const cell of row.cells) {
      const label = cell.colSpan > 1 ? '' : (heads[col] ?? '')
      const text = (cell.textContent ?? '').trim()
      const blank = (text === '' || text === '—') && !cell.querySelector('button, a, img, svg, input')
      if (blank !== (cell.dataset.blank !== undefined)) {
        if (blank) cell.dataset.blank = ''
        else delete cell.dataset.blank
      }
      if (cell.dataset.label === undefined || cell.dataset.auto === '1') {
        if (label) {
          cell.dataset.label = label
          cell.dataset.auto = '1'
        } else if (cell.dataset.auto === '1') {
          delete cell.dataset.label
        }
      }
      col += cell.colSpan
    }
  }
}

/**
 * A table that never scrolls sideways. Below `stackBelow` pixels of its own width (not the
 * window's: a table beside a detail panel counts its own room) rows stack into labelled blocks.
 * Pick it from the column count: about 150 px per column the design shows side by side.
 * `stack="lines"` stacks a row into two short lines instead, for lists you scan by name.
 */
function Table({
  className,
  stackBelow = 640,
  stack = 'blocks',
  ...props
}: React.ComponentProps<'table'> & { stackBelow?: number; stack?: 'blocks' | 'lines' }) {
  const box = useRef<HTMLDivElement>(null)
  const [stacked, setStacked] = useState(false)

  useLayoutEffect(() => {
    const el = box.current
    if (!el) return
    const measure = () => setStacked(el.clientWidth < stackBelow)
    measure()
    const resize = new ResizeObserver(measure)
    resize.observe(el)
    return () => resize.disconnect()
  }, [stackBelow])

  // Rows come and go with polling; keep their labels in step with the header.
  useLayoutEffect(() => {
    const table = box.current?.querySelector('table')
    if (!table) return
    labelCells(table)
    const watch = new MutationObserver(() => labelCells(table))
    watch.observe(table, { childList: true, characterData: true, subtree: true })
    return () => watch.disconnect()
  }, [])

  return (
    <div ref={box} className="ftable min-w-0" data-stack={stack} data-stacked={stacked ? '' : undefined}>
      <table className={cn('w-full border-collapse', className)} {...props} />
    </div>
  )
}

function TableHeader({ className, ...props }: React.ComponentProps<'thead'>) {
  return <thead className={cn('text-[12.5px] text-muted-foreground [&>tr]:border-b [&>tr]:border-divider', className)} {...props} />
}

function TableBody(props: React.ComponentProps<'tbody'>) {
  return <tbody {...props} />
}

function TableRow({ className, ...props }: React.ComponentProps<'tr'>) {
  return <tr className={cn('border-t border-divider transition-colors first:border-t-0 [tbody>&]:hover:bg-[color-mix(in_oklab,var(--ink)_2.5%,transparent)]', className)} {...props} />
}

function TableHead({ className, ...props }: React.ComponentProps<'th'>) {
  return (
    <th
      scope="col"
      className={cn('h-9 px-3 py-0 text-left font-medium first:pl-4 last:pr-4', className)}
      {...props}
    />
  )
}

function TableCell({ className, ...props }: React.ComponentProps<'td'>) {
  return (
    <td
      className={cn('px-3 py-2.5 break-words first:pl-4 last:pr-4', className)}
      {...props}
    />
  )
}

/** The foot of a list that opened short: shows the rest, and folds it again. */
function ShowAll({ n, open, onToggle }: { n: number; open: boolean; onToggle: () => void }) {
  return (
    <button
      type="button"
      aria-expanded={open}
      onClick={onToggle}
      className="flex h-10 w-full cursor-pointer items-center justify-center border-0 border-t border-divider bg-transparent text-[13px] text-muted-foreground transition-colors hover:bg-inner hover:text-ink"
    >
      {open ? 'Show fewer' : `Show all ${n.toLocaleString('en-GB')}`}
    </button>
  )
}

/** The foot of a long list that loads a page at a time: how far you are, and the next page. */
function ShowMore({
  shown,
  total,
  step = 50,
  busy = false,
  note,
  onMore,
}: {
  shown: number
  /** Undefined when nobody counted: there's more, and that's all it says. */
  total?: number
  step?: number
  busy?: boolean
  /** Something to know about the whole list, after the count. */
  note?: string
  onMore: () => void
}) {
  const more = total === undefined || shown < total
  if (!more && !note) return null
  const count = (n: number) => n.toLocaleString('en-GB')
  return (
    <div className="flex min-h-11 items-center justify-between gap-3 border-t border-divider px-4 py-1.5 text-[13px] text-muted-foreground">
      <span className="tabular-nums">
        {total === undefined ? `${count(shown)} so far` : more ? `${count(shown)} of ${count(total)}` : count(total)}
        {note ? <span className="@max-[600px]/pane:hidden"> · {note}</span> : null}
      </span>
      {more ? (
        <button
          type="button"
          disabled={busy}
          onClick={onMore}
          className="h-8 cursor-pointer rounded-full border border-border bg-transparent px-3.5 text-[13px] text-heading transition-colors hover:bg-inner disabled:cursor-default disabled:opacity-60"
        >
          {busy ? 'Loading…' : `Show ${count(total === undefined ? step : Math.min(step, total - shown))} more`}
        </button>
      ) : null}
    </div>
  )
}

export { ShowAll, ShowMore, Table, TableBody, TableCell, TableHead, TableHeader, TableRow }
