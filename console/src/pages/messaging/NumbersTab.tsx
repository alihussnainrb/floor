import { PlusIcon } from 'lucide-react'
import { useState } from 'react'

import { MessagingHeader } from '@/components/messaging/shared'
import {
  AddNumberSheet,
  NumberBadge,
  NumberSheet,
  capLabel,
  formatPhone,
  statusLabel,
} from '@/components/messaging/numbers'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { errorMessage } from '@/lib/api'
import { useNumbers, useProjects } from '@/lib/queries'
import { useProjectSlug } from '@/lib/scope'
import { formatWhen } from '@/lib/utils'

const STATUSES = [
  { value: '', label: 'Any status' },
  { value: 'active', label: 'Active' },
  { value: 'warming', label: 'Warming up' },
  { value: 'connected', label: 'Connected' },
  { value: 'pending_link', label: 'Waiting to link' },
  { value: 'paused', label: 'Paused' },
  { value: 'trouble', label: 'Needs attention' },
]

const TROUBLE = ['reconnecting', 'disconnected', 'logged_out', 'banned']

export function NumbersTab() {
  // On a project's page, only its own numbers (not unassigned ones).
  const scoped = useProjectSlug()
  const numbers = useNumbers(true, scoped)
  const projects = useProjects()
  const [query, setQuery] = useState('')
  const [chosen, setProject] = useState('')
  const project = scoped ?? chosen
  const [status, setStatus] = useState('')
  const [adding, setAdding] = useState(false)
  const [addKey, setAddKey] = useState(0)
  const [openId, setOpenId] = useState<string | null>(null)
  const [sheetOpen, setSheetOpen] = useState(false)
  const all = (numbers.data ?? []).filter((n) => !scoped || n.project === scoped)
  const projectName = (slug?: string | null) => projects.data?.find((p) => p.slug === slug)?.name ?? slug
  const q = query.trim().toLowerCase().replace(/\s/g, '')
  const list = all.filter(
    (n) =>
      (!q || n.label.toLowerCase().replace(/\s/g, '').includes(q) || (n.phone ?? '').includes(q.replace(/^0/, ''))) &&
      (!project || (project === '-' ? !n.project : n.project === project)) &&
      (!status || (status === 'trouble' ? TROUBLE.includes(n.status) : n.status === status)),
  )
  const openAdd = () => {
    setAddKey((k) => k + 1)
    setAdding(true)
  }

  return (
    <>
      <MessagingHeader
        title={scoped ? 'WhatsApp' : 'WhatsApp numbers'}
        description={
          scoped
            ? 'The numbers this project sends from.'
            : 'Phones linked through OpenWA. Products send with the messages API and get replies on their webhooks; Floor picks the number, paces sends and fails over to backups.'
        }
        actions={
          <Button onClick={openAdd}>
            <PlusIcon className="size-4" />
            Add number
          </Button>
        }
      />
      {numbers.error ? <Alert tone="danger">{errorMessage(numbers.error)}</Alert> : null}

      {all.length ? (
        <div className="flex flex-wrap items-center gap-2.5">
          <label htmlFor="wa-filter" className="sr-only">Filter numbers</label>
          <Input
            id="wa-filter"
            type="search"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Filter by number or label"
            className="max-w-[360px] min-w-0 flex-[1_1_240px]"
          />
          {scoped ? null : (
            <div className="w-[190px]">
              <Select
                aria-label="Project"
                value={project}
                onValueChange={setProject}
                options={[
                  { value: '', label: 'All projects' },
                  ...(projects.data ?? []).map((p) => ({ value: p.slug, label: p.name })),
                  { value: '-', label: 'Not assigned' },
                ]}
              />
            </div>
          )}
          <div className="w-[190px]">
            <Select aria-label="Status" value={status} onValueChange={setStatus} options={STATUSES} />
          </div>
        </div>
      ) : null}

      {numbers.isPending ? <p className="m-0 text-muted-foreground">Loading numbers…</p> : null}
      {all.length > 0 && list.length === 0 ? (
        <Card className="px-6 py-8 text-subtle">No numbers match these filters.</Card>
      ) : null}
      {numbers.isSuccess && all.length === 0 ? (
        <Card className="flex flex-col items-start gap-3 px-6 py-8">
          <h2 className="m-0 text-base font-medium">No WhatsApp numbers yet</h2>
          <p className="m-0 max-w-[600px] text-subtle">
            Link a phone with a dedicated SIM by scanning a QR code or typing a pairing code. Floor warms it
            up over 14 days, then {scoped ? 'this project sends' : 'products send'} through it with the
            messages API.
          </p>
          <Button onClick={openAdd}>
            <PlusIcon className="size-4" />
            Add number
          </Button>
        </Card>
      ) : null}

      {list.length ? (
        <Card aria-label="Numbers" className="overflow-hidden">
          <Table stackBelow={720}>
            <TableHeader>
              <TableRow>
                <TableHead>Number</TableHead>
                {scoped ? null : <TableHead>Project</TableHead>}
                <TableHead>Status</TableHead>
                <TableHead>Sent today</TableHead>
                <TableHead>Last activity</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {list.map((n) => (
                <TableRow
                  key={n.id}
                  onClick={() => {
                    setOpenId(n.id)
                    setSheetOpen(true)
                  }}
                  className="cursor-pointer hover:bg-background"
                >
                  <TableCell>
                    <button
                      type="button"
                      aria-label={`${n.label}, ${statusLabel(n)}`}
                      onClick={() => {
                        setOpenId(n.id)
                        setSheetOpen(true)
                      }}
                      className="cursor-pointer border-0 bg-transparent p-0 text-left"
                    >
                      <div className={`font-mono text-[13px] font-medium ${n.phone ? 'text-heading' : 'text-subtle'}`}>
                        {formatPhone(n.phone) ?? 'Not linked yet'}
                      </div>
                      <div className="text-[14px] text-muted-foreground">
                        {n.label}
                        {scoped && n.role === 'backup' ? ' · backup' : null}
                      </div>
                    </button>
                  </TableCell>
                  {scoped ? null : (
                    <TableCell className={n.project ? '' : 'text-muted-foreground'}>
                      {n.project ? projectName(n.project) : 'Not assigned'}
                      {n.project && n.role === 'backup' ? <span className="text-muted-foreground"> · backup</span> : null}
                    </TableCell>
                  )}
                  <TableCell>
                    <NumberBadge n={n} withNote />
                  </TableCell>
                  <TableCell>
                    {['pending_link', 'logged_out', 'banned'].includes(n.status) ? (
                      <span className="text-muted-foreground">—</span>
                    ) : (
                      <>
                        {n.sent_today.toLocaleString('en-US')} <span className="text-muted-foreground">of {capLabel(n)}</span>
                      </>
                    )}
                  </TableCell>
                  <TableCell className="text-subtle">
                    {n.last_activity_at
                      ? formatWhen(n.last_activity_at)
                      : n.linked_at
                        ? `Linked ${formatWhen(n.linked_at)}`
                        : `Added ${formatWhen(n.created_at)}`}
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
          {list.length === 0 ? <p className="m-0 px-5 py-6 text-subtle">No numbers match.</p> : null}
        </Card>
      ) : null}

      <AddNumberSheet key={addKey} open={adding} onOpenChange={setAdding} />
      <NumberSheet n={all.find((n) => n.id === openId)} open={sheetOpen} onOpenChange={setSheetOpen} />
    </>
  )
}
