import { EllipsisIcon, PlusIcon } from 'lucide-react'
import { useState } from 'react'
import type * as React from 'react'
import { Link } from 'react-router'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { BackupsCard } from '@/components/data/BackupsCard'
import { ConnectionDialog } from '@/components/data/ConnectionDialog'
import { CreateCacheDialog } from '@/components/data/CreateCacheDialog'
import { CreateDatabaseDialog, EditDatabaseDialog } from '@/components/data/DatabaseDialogs'
import { IngestCard } from '@/components/data/IngestCard'
import { KvBrowserDialog } from '@/components/data/KvBrowserDialog'
import { projectColor } from '@/components/ProjectAvatar'
import { Alert } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardHeader, CardTitle } from '@/components/ui/card'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table'
import { type Connection, type Database, errorMessage, type KvNamespace } from '@/lib/api'
import {
  useCacheServer,
  useKvNamespaces,
  useDatabaseServer,
  useDeleteCache,
  useDeleteDatabase,
  useRotateCachePassword,
  useRotateDatabasePassword,
} from '@/lib/queries'
import { paths } from '@/lib/paths'
import { useProjectSlug } from '@/lib/scope'
import { formatBytes } from '@/lib/utils'

function PresenceBadge({ present, missing }: { present: boolean | null; missing: string }) {
  if (present === false) return <Badge tone="danger">{missing}</Badge>
  if (present === null) return <Badge tone="neutral">Unknown</Badge>
  return <Badge tone="success">Healthy</Badge>
}

function RowMenu({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button variant="ghost" size="icon" aria-label={label}>
          <EllipsisIcon className="size-[18px]" />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent>{children}</DropdownMenuContent>
    </DropdownMenu>
  )
}

type Shown = { kind: 'database' | 'cache'; slug: string; connection?: Connection; rotated?: boolean }
type Pending = { kind: 'database' | 'cache'; action: 'rotate' | 'delete'; slug: string }

/**
 * Databases on the server. On a project's page, only the project's own (and a way to create it
 * when it has none); on Floor's Backups page, every project's and Floor's own.
 */
function DatabasesCard({ onShow, onAsk }: { onShow: (s: Shown) => void; onAsk: (p: Pending) => void }) {
  const server = useDatabaseServer()
  const scoped = useProjectSlug()
  const [creating, setCreating] = useState(false)
  const [editing, setEditing] = useState<Database | null>(null)
  const s = server.data
  const databases = (s?.databases ?? []).filter((d) => !scoped || d.project === scoped)
  const platform = scoped ? null : (s?.platform ?? null)
  const used = databases.reduce((n, d) => n + (d.size_bytes ?? 0), 0) + (platform?.size_bytes ?? 0)
  const canCreate = !scoped || (!!s && databases.length === 0)

  return (
    <Card aria-labelledby="db-list" className="overflow-hidden">
      <CardHeader className="flex-wrap pb-1.5">
        <CardTitle id="db-list">{scoped ? 'Database' : 'Databases'}</CardTitle>
        <div className="flex flex-wrap items-center gap-3">
          {s?.reachable && !scoped ? (
            <span className="text-[14px] text-subtle">
              {formatBytes(used)} used · {s.connections} of {s.max_connections} connections
            </span>
          ) : null}
          {canCreate ? (
            <Button size="sm" onClick={() => setCreating(true)} disabled={!s?.reachable}>
              <PlusIcon className="size-4" aria-hidden="true" />
              Create database
            </Button>
          ) : null}
        </div>
      </CardHeader>
      {server.error ? (
        <p className="m-0 px-5 pb-5 text-destructive">{errorMessage(server.error)}</p>
      ) : !s ? (
        <p className="m-0 px-5 pb-5 text-muted-foreground">Loading databases…</p>
      ) : (
        <>
          {!s.reachable ? (
            <div className="px-5 pb-3">
              <Alert tone="danger">
                Floor can&apos;t reach the database server at <span className="font-mono">{s.host}</span>
                {s.error ? `: ${s.error}` : '.'}
              </Alert>
            </div>
          ) : null}
          {scoped && databases.length === 0 ? (
            <p className="m-0 px-5 pb-5 text-[14px] text-subtle">
              This project has no database yet. Create one when the product is ready to move to
              Floor.
            </p>
          ) : (
            <Table stackBelow={860} className="text-[14px]">
              <TableHeader>
                <tr>
                  <TableHead>Database</TableHead>
                  <TableHead>Extensions</TableHead>
                  <TableHead>Size</TableHead>
                  <TableHead>Connections</TableHead>
                  <TableHead>Status</TableHead>
                  <TableHead>
                    <span className="sr-only">Actions</span>
                  </TableHead>
                </tr>
              </TableHeader>
              <TableBody>
                {databases.map((d) => (
                  <TableRow key={d.name} className={d.present === false ? 'bg-destructive-bg' : ''}>
                    <TableCell>
                      <span className="font-mono font-medium" style={{ color: projectColor(d.project) }}>
                        {d.name}
                      </span>{' '}
                      <span className="text-muted-foreground">· role {d.role}</span>
                    </TableCell>
                    <TableCell>
                      {d.extensions.length
                        ? d.extensions
                            .map((e) => s.extensions.find((x) => x.name === e)?.label.split(' (')[0] ?? e)
                            .join(', ')
                        : '—'}
                    </TableCell>
                    <TableCell>{d.size_bytes === null ? '—' : formatBytes(d.size_bytes)}</TableCell>
                    <TableCell>
                      {d.connections ?? '—'} <span className="text-muted-foreground">of {d.connection_limit}</span>
                    </TableCell>
                    <TableCell>
                      <PresenceBadge present={d.present} missing="Missing on server" />
                    </TableCell>
                    <TableCell data-actions className="w-12 py-1.5 text-right">
                      <RowMenu label={`Actions for the ${d.name} database`}>
                        <DropdownMenuItem onSelect={() => onShow({ kind: 'database', slug: d.project })}>
                          Connection details
                        </DropdownMenuItem>
                        <DropdownMenuItem onSelect={() => setEditing(d)} disabled={d.present === false}>
                          Extensions and limit…
                        </DropdownMenuItem>
                        <DropdownMenuItem
                          onSelect={() => onAsk({ kind: 'database', action: 'rotate', slug: d.project })}
                        >
                          Rotate password…
                        </DropdownMenuItem>
                        <DropdownMenuSeparator />
                        <DropdownMenuItem
                          tone="danger"
                          onSelect={() => onAsk({ kind: 'database', action: 'delete', slug: d.project })}
                        >
                          Delete database…
                        </DropdownMenuItem>
                      </RowMenu>
                    </TableCell>
                  </TableRow>
                ))}
                {platform ? (
                  <TableRow>
                    <TableCell>
                      <span className="font-mono text-heading">{platform.name}</span>{' '}
                      <span className="text-muted-foreground">· Floor itself</span>
                    </TableCell>
                    <TableCell>—</TableCell>
                    <TableCell>{formatBytes(platform.size_bytes)}</TableCell>
                    <TableCell>{platform.connections}</TableCell>
                    <TableCell>
                      <Badge tone="success">Healthy</Badge>
                    </TableCell>
                    <TableCell />
                  </TableRow>
                ) : null}
              </TableBody>
            </Table>
          )}
          {scoped && databases.length > 0 ? (
            <p className="m-0 border-t border-divider px-5 py-3 text-[14px] text-subtle">
              Backed up with the rest of Floor. See <Link to={paths.backups}>Backups</Link>.
            </p>
          ) : null}
          {!scoped && databases.length === 0 ? (
            <p className="m-0 border-t border-divider px-5 py-4 text-[14px] text-subtle">
              No project databases yet. Products keep their current databases until they move to
              Floor; create one here when a product is ready.
            </p>
          ) : null}
          <CreateDatabaseDialog
            open={creating}
            onOpenChange={setCreating}
            extensions={s.extensions}
            taken={s.databases.map((d) => d.project)}
            onCreated={(db) => onShow({ kind: 'database', slug: db.project })}
          />
          <EditDatabaseDialog
            db={editing}
            onOpenChange={(o) => !o && setEditing(null)}
            extensions={s.extensions}
          />
        </>
      )}
    </Card>
  )
}

function KvCard({ onShow, onAsk }: { onShow: (s: Shown) => void; onAsk: (p: Pending) => void }) {
  const namespaces = useKvNamespaces()
  const server = useCacheServer()
  const [creating, setCreating] = useState(false)
  const [browsing, setBrowsing] = useState<string | null>(null)
  const scoped = useProjectSlug()
  const s = server.data
  const caches = new Map((s?.caches ?? []).map((c) => [c.project, c]))
  // A project's namespace exists before it holds a key; show it on the project's page anyway.
  const all = namespaces.data ?? []
  const rows: KvNamespace[] = !scoped
    ? all
    : all.filter((n) => n.project === scoped).slice(0, 1).concat(
        all.some((n) => n.project === scoped)
          ? []
          : [{ project: scoped, keys: 0, bytes: 0, reads_per_minute: 0, cached_keys: null }],
      )
  const canAdd = !!s?.configured && (!scoped || !caches.has(scoped))

  return (
    <Card aria-labelledby="db-kv" className="min-w-0 overflow-hidden">
      <CardHeader className="flex-wrap pb-1.5">
        <CardTitle id="db-kv">{scoped ? 'Key-value and cache' : 'KV namespaces'}</CardTitle>
        <div className="flex flex-wrap items-center gap-3">
          {s?.reachable && s.used_memory_bytes !== null && !scoped ? (
            <span className="text-[14px] text-subtle">
              Valkey {s.version} · {formatBytes(s.used_memory_bytes)}
              {s.max_memory_bytes ? ` of ${formatBytes(s.max_memory_bytes)}` : ''}
            </span>
          ) : null}
          {canAdd ? (
            <Button size="sm" variant="secondary" onClick={() => setCreating(true)} disabled={!s?.reachable}>
              <PlusIcon className="size-4" aria-hidden="true" />
              Add cache
            </Button>
          ) : null}
        </div>
      </CardHeader>
      {s && s.configured && !s.reachable ? (
        <div className="px-5 pb-3">
          <Alert tone="danger">
            Floor can&apos;t reach Valkey at <span className="font-mono">{s.host}</span>
            {s.error ? `: ${s.error}` : '.'}
          </Alert>
        </div>
      ) : null}
      {namespaces.error ? (
        <p className="m-0 px-5 pb-5 text-destructive">{errorMessage(namespaces.error)}</p>
      ) : namespaces.isPending ? (
        <p className="m-0 px-5 pb-5 text-muted-foreground">Loading namespaces…</p>
      ) : (
        <Table stackBelow={600} className="text-[14px]">
          <TableHeader>
            <tr>
              <TableHead>Namespace</TableHead>
              <TableHead>Durable keys</TableHead>
              <TableHead>Cached keys</TableHead>
              <TableHead>Reads / min</TableHead>
              <TableHead>Cache</TableHead>
              <TableHead>
                <span className="sr-only">Actions</span>
              </TableHead>
            </tr>
          </TableHeader>
          <TableBody>
            {rows.map((n) => {
              const cache = caches.get(n.project)
              return (
                <TableRow key={n.project}>
                  <TableCell className="font-mono font-medium" style={{ color: projectColor(n.project) }}>
                    {n.project}
                  </TableCell>
                  <TableCell>
                    {n.keys ? n.keys.toLocaleString() : '—'}
                    {n.keys ? <span className="text-muted-foreground"> · {formatBytes(n.bytes)}</span> : null}
                  </TableCell>
                  <TableCell>{cache && n.cached_keys !== null ? n.cached_keys.toLocaleString() : '—'}</TableCell>
                  <TableCell>{n.reads_per_minute.toLocaleString()}</TableCell>
                  <TableCell>
                    {cache ? (
                      <PresenceBadge present={cache.present} missing="Restoring" />
                    ) : (
                      <span className="text-muted-foreground">None</span>
                    )}
                  </TableCell>
                  <TableCell data-actions className="w-12 py-1.5 text-right">
                    <RowMenu label={`Actions for the ${n.project} namespace`}>
                      <DropdownMenuItem onSelect={() => setBrowsing(n.project)}>Browse keys</DropdownMenuItem>
                      {cache ? (
                        <>
                          <DropdownMenuItem onSelect={() => onShow({ kind: 'cache', slug: n.project })}>
                            Cache connection details
                          </DropdownMenuItem>
                          <DropdownMenuItem
                            onSelect={() => onAsk({ kind: 'cache', action: 'rotate', slug: n.project })}
                          >
                            Rotate cache password…
                          </DropdownMenuItem>
                          <DropdownMenuSeparator />
                          <DropdownMenuItem
                            tone="danger"
                            onSelect={() => onAsk({ kind: 'cache', action: 'delete', slug: n.project })}
                          >
                            Delete cache…
                          </DropdownMenuItem>
                        </>
                      ) : null}
                    </RowMenu>
                  </TableCell>
                </TableRow>
              )
            })}
          </TableBody>
        </Table>
      )}
      {s && !s.configured ? (
        <p className="m-0 border-t border-divider px-5 py-3 text-[14px] text-subtle">
          Project caches are off: set <span className="font-mono">data.valkey_url</span> in
          floord&apos;s config.
        </p>
      ) : null}
      <CreateCacheDialog
        open={creating}
        onOpenChange={setCreating}
        taken={s?.caches.map((c) => c.project) ?? []}
        onCreated={(slug) => onShow({ kind: 'cache', slug })}
      />
      <KvBrowserDialog slug={browsing} onOpenChange={(o) => !o && setBrowsing(null)} />
    </Card>
  )
}

/** The confirm and connection dialogs the cards' row actions open. */
function useRowActions() {
  const [shown, setShown] = useState<Shown | null>(null)
  // `pending` outlives `asking` so the dialog keeps its text while it animates closed.
  const [pending, setPending] = useState<Pending | null>(null)
  const [asking, setAsking] = useState(false)
  const ask = (p: Pending) => {
    setPending(p)
    setAsking(true)
  }
  const deleteDb = useDeleteDatabase()
  const deleteCache = useDeleteCache()
  const rotateDb = useRotateDatabasePassword()
  const rotateCache = useRotateCachePassword()

  async function confirm() {
    if (!pending) return
    const { kind, action, slug } = pending
    if (action === 'delete') {
      await (kind === 'database' ? deleteDb : deleteCache).mutateAsync(slug)
      return
    }
    const connection = await (kind === 'database' ? rotateDb : rotateCache).mutateAsync(slug)
    setShown({ kind, slug, connection, rotated: true })
  }

  const what = pending?.kind === 'database' ? 'database' : 'cache'
  const dialogs = (
    <>
      <ConfirmDialog
        open={asking}
        onOpenChange={setAsking}
        title={
          pending?.action === 'delete'
            ? `Delete the ${pending.slug} ${what}?`
            : `Rotate the ${pending?.slug} ${what} password?`
        }
        description={
          pending?.action === 'delete' ? (
            pending.kind === 'database' ? (
              <p className="m-0">
                This drops the database and its role, disconnecting everyone. Every table and row
                in it is gone for good.
              </p>
            ) : (
              <p className="m-0">
                This removes the Valkey user, disconnects its clients and deletes every key under{' '}
                <span className="font-mono">{pending.slug}:</span>.
              </p>
            )
          ) : (
            <p className="m-0">
              New connections need the new password. Connections already open stay open until
              they disconnect, so update the product right after.
            </p>
          )
        }
        confirmLabel={pending?.action === 'delete' ? `Delete ${what}` : 'Rotate password'}
        typeToConfirm={pending?.action === 'delete' ? pending.slug : undefined}
        onConfirm={confirm}
      />
      {shown ? (
        <ConnectionDialog
          open
          onOpenChange={(o) => !o && setShown(null)}
          kind={shown.kind}
          slug={shown.slug}
          connection={shown.connection}
          rotated={shown.rotated}
        />
      ) : null}
    </>
  )
  return { onShow: setShown, onAsk: ask, dialogs }
}

/** A project's database, its ingest rules, and its key-value namespace and cache. */
export function DatabasesTab() {
  const { onShow, onAsk, dialogs } = useRowActions()
  return (
    <>
      <DatabasesCard onShow={onShow} onAsk={onAsk} />
      <IngestCard />
      <KvCard onShow={onShow} onAsk={onAsk} />
      {dialogs}
    </>
  )
}

/** For Floor's Backups page: the backups, and every database on the server (Floor's own too). */
export function ServerDatabases() {
  const { onShow, onAsk, dialogs } = useRowActions()
  return (
    <>
      <div className="flex flex-wrap items-start gap-4">
        <BackupsCard />
      </div>
      <DatabasesCard onShow={onShow} onAsk={onAsk} />
      {dialogs}
    </>
  )
}
