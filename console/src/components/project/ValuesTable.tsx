import { EllipsisIcon } from 'lucide-react'

import { Button } from '@/components/ui/button'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { formatWhen } from '@/lib/utils'

import { KindBadge, ShownValue } from './ValueKind'

export interface ShownRow {
  key: string
  name: string
  secret: boolean
  value?: string | null
  updated_at: string
  /** After the date: `v3`. */
  note?: string
}

/** The names and values of a project's variables. A row opens its change; its menu can also remove it. */
export function ValuesTable({ rows, onEdit, onRemove }: { rows: ShownRow[]; onEdit: (key: string) => void; onRemove: (key: string) => void }) {
  return (
    <Table stackBelow={620} stack="lines" className="text-[14px]">
      <TableHeader>
        <TableRow>
          <TableHead className="w-[34%]">Name</TableHead>
          <TableHead>Kind</TableHead>
          <TableHead>Value</TableHead>
          <TableHead>Changed</TableHead>
          <TableHead>
            <span className="sr-only">Actions</span>
          </TableHead>
        </TableRow>
      </TableHeader>
      <TableBody>
        {rows.map((v) => (
          <TableRow key={v.key} onClick={() => onEdit(v.key)} className="cursor-pointer">
            <TableCell className="font-mono text-[13px] break-all text-ink">{v.name}</TableCell>
            <TableCell>
              <KindBadge secret={v.secret} />
            </TableCell>
            <TableCell className="max-w-[280px] truncate text-left" title={v.secret ? undefined : (v.value ?? undefined)}>
              <ShownValue secret={v.secret} value={v.value} />
            </TableCell>
            <TableCell className="whitespace-nowrap text-muted-foreground">
              {formatWhen(v.updated_at)}
              {v.note ? <span className="text-faint"> · {v.note}</span> : null}
            </TableCell>
            {/* The menu is its own: its clicks don't open the row. */}
            <TableCell data-actions className="text-right" onClick={(e) => e.stopPropagation()}>
              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <Button variant="ghost" size="icon" aria-label={`Actions for ${v.name}`}>
                    <EllipsisIcon className="size-[18px]" />
                  </Button>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="end">
                  <DropdownMenuItem onSelect={() => onEdit(v.key)}>{v.secret ? 'Replace…' : 'Change…'}</DropdownMenuItem>
                  <DropdownMenuItem tone="danger" onSelect={() => onRemove(v.key)}>
                    Remove…
                  </DropdownMenuItem>
                </DropdownMenuContent>
              </DropdownMenu>
            </TableCell>
          </TableRow>
        ))}
      </TableBody>
    </Table>
  )
}
