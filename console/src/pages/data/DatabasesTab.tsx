import { useQuery } from '@tanstack/react-query'
import { siPostgresql } from 'simple-icons'
import { CodeIcon, EllipsisIcon, PlugIcon, PlusIcon } from 'lucide-react'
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
import { api, type Connection, type Database, errorMessage, type KvNamespace } from '@/lib/api'
import { PageHeader } from '@/components/layout/PageHeader'
import {
  useCacheServer,
  useKvNamespaces,
  useDatabaseServer,
  useProject,
  useProjectData,
  useDeleteCache,
  useDeleteDatabase,
  useRotateCachePassword,
  useRotateDatabasePassword,
} from '@/lib/queries'
import { paths } from '@/lib/paths'
import { useProjectSlug } from '@/lib/scope'
import { formatAgo, formatBytes } from '@/lib/utils'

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
  const slug = useProjectSlug() ?? ''
  const { onShow, onAsk, dialogs } = useRowActions()
  const { db, cache } = useProjectData(slug)
  const server = useDatabaseServer()
  const project = useProject(slug).data
  const d = db.data && 'name' in db.data ? db.data : null
  const schema = useQuery({ queryKey: ['projects', slug, 'sql', 'schema'], queryFn: () => api.sqlSchema(slug), enabled: !!d })
  const [creating, setCreating] = useState(false)
  const [editing, setEditing] = useState(false)
  const tables = [...(schema.data ?? [])].filter((t) => t.kind === 'table').sort((a, b) => (b.rows_estimate ?? 0) - (a.rows_estimate ?? 0))
  const c = cache.data && 'username' in cache.data ? cache.data : null
  const extLabel = (e: string) => server.data?.extensions.find((x) => x.name === e)?.label.split(' (')[0] ?? e

  return (
    <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
      <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-5">
        <PageHeader
          title="Database and key-value"
          description={
            <>
              Postgres for {project?.name ?? 'this project'}, and the key-value store your backend reads with <span className="font-mono text-[13px]">cx.kv_get</span>.
            </>
          }
          actions={
            d ? (
              <>
                <Button variant="secondary" onClick={() => onShow({ kind: 'database', slug })}>
                  <PlugIcon aria-hidden="true" />
                  Connection details
                </Button>
                <Button asChild>
                  <Link to={paths.sql(slug)} className="no-underline">
                    <CodeIcon aria-hidden="true" />
                    Open SQL editor
                  </Link>
                </Button>
              </>
            ) : null
          }
        />

        {db.isPending ? (
          <div className="h-24 animate-pulse rounded-xl bg-muted" />
        ) : !d ? (
          <Card className="items-start gap-3 p-6">
            <h2 className="m-0 text-[17px] font-medium text-heading">No database yet</h2>
            <p className="m-0 max-w-[600px] text-muted-foreground">
              Create one when the product is ready to move to Floor. Your backend gets it as <span className="font-mono text-[13px]">DATABASE_URL</span> on its next deploy.
            </p>
            <Button onClick={() => setCreating(true)} disabled={!server.data?.reachable}>
              <PlusIcon aria-hidden="true" />
              Create database
            </Button>
          </Card>
        ) : (
          <>
            {d.present === false ? <Alert tone="danger">Floor has a record of this database but it's gone from the server.</Alert> : null}
            <section aria-label="Database numbers" className="grid grid-cols-[repeat(auto-fit,minmax(150px,1fr))] overflow-hidden rounded-xl border border-border">
              {[
                { label: 'Database size', value: d.size_bytes === null ? '—' : formatBytes(d.size_bytes), note: `${tables.length || '…'} tables` },
                { label: 'Connections', value: String(d.connections ?? '—'), unit: `of ${d.connection_limit}`, note: 'Open right now' },
                { label: 'Rows', value: tables.length ? new Intl.NumberFormat('en-GB', { notation: 'compact' }).format(tables.reduce((n, t) => n + Math.max(0, t.rows_estimate ?? 0), 0)) : '—', note: 'Estimated, all tables' },
                { label: 'Password', value: d.password_rotated_at ? formatAgo(d.password_rotated_at, true) : 'Never', note: d.password_rotated_at ? 'Last rotated' : 'rotated since it was made' },
              ].map((t) => (
                <div key={t.label} className="flex flex-col gap-1.5 border-divider px-5 pt-3.5 pb-3 [&:not(:last-child)]:border-r">
                  <div className="text-[12.5px] text-muted-foreground">{t.label}</div>
                  <div className="text-[22px] leading-tight font-semibold tracking-[-0.02em] text-ink tabular-nums">
                    {t.value}
                    {t.unit ? <span className="ml-1 text-[13px] font-normal tracking-normal text-faint">{t.unit}</span> : null}
                  </div>
                  <div className="text-[12.5px] text-faint">{t.note}</div>
                </div>
              ))}
            </section>

            <Card aria-labelledby="db-tables" className="gap-0 overflow-hidden p-0">
              <div className="flex flex-wrap items-center justify-between gap-2 border-b border-divider px-5 py-3.5">
                <div>
                  <h2 id="db-tables" className="m-0 text-[15px] font-medium text-heading">
                    Biggest tables
                  </h2>
                  <p className="m-0 mt-0.5 text-[13.5px] text-muted-foreground">
                    Database <span className="font-mono">{d.name}</span> · role <span className="font-mono">{d.role}</span>
                    {d.extensions.length ? ` · with ${d.extensions.map(extLabel).join(', ')}` : ''}
                  </p>
                </div>
                {tables.length ? (
                  <Link to={paths.sql(slug)} className="text-[13.5px] text-muted-foreground no-underline hover:text-ink">
                    All {tables.length} tables
                  </Link>
                ) : null}
              </div>
              {schema.isPending ? (
                <div className="m-5 h-16 animate-pulse rounded-md bg-muted" />
              ) : schema.error ? (
                <p className="m-0 px-5 py-4 text-destructive">{errorMessage(schema.error)}</p>
              ) : tables.length === 0 ? (
                <p className="m-0 px-5 py-4 text-subtle">No tables yet. Your backend's migrations make them, or start one in the SQL editor.</p>
              ) : (
                <Table stackBelow={640} className="text-[14px]">
                  <TableHeader>
                    <tr>
                      <TableHead className="pl-5">Table</TableHead>
                      <TableHead className="text-right">Rows</TableHead>
                      <TableHead className="text-right">Columns</TableHead>
                      <TableHead className="pr-5">Primary key</TableHead>
                    </tr>
                  </TableHeader>
                  <TableBody>
                    {tables.slice(0, 6).map((t) => (
                      <TableRow key={`${t.schema}.${t.name}`}>
                        <TableCell className="pl-5 font-mono text-heading">
                          {t.schema === 'public' ? '' : <span className="text-muted-foreground">{t.schema}.</span>}
                          {t.name}
                        </TableCell>
                        <TableCell className="text-right tabular-nums">{t.rows_estimate == null || t.rows_estimate < 0 ? '—' : t.rows_estimate.toLocaleString('en-GB')}</TableCell>
                        <TableCell className="text-right tabular-nums">{t.columns.length}</TableCell>
                        <TableCell className="pr-5 font-mono text-muted-foreground">
                          {t.columns.filter((x) => x.primary_key).map((x) => x.name).join(', ') || '—'}
                        </TableCell>
                      </TableRow>
                    ))}
                  </TableBody>
                </Table>
              )}
            </Card>
          </>
        )}

        <KvCard onShow={onShow} onAsk={onAsk} />
        <IngestCard />
      </div>

      <aside aria-label="About this project's data" className="flex min-w-0 flex-[1_1_260px] flex-col gap-7 text-[14px] lg:max-w-[320px] lg:border-l lg:border-divider lg:pl-8">
        {d ? (
          <section aria-labelledby="db-about" className="flex flex-col">
            <div className="mb-1.5 flex items-center justify-between">
              <h2 id="db-about" className="m-0 text-[12px] font-medium text-faint">
                Database
              </h2>
              <button type="button" onClick={() => setEditing(true)} className="cursor-pointer border-0 bg-transparent p-0 text-[13px] text-muted-foreground hover:text-ink">
                Edit
              </button>
            </div>
            <dl className="m-0">
              <RailRow label="Database" mono>{d.name}</RailRow>
              <RailRow label="Role" mono>{d.role}</RailRow>
              <RailRow label="Engine">
                <span className="inline-flex items-center gap-1.5">
                  <svg viewBox="0 0 24 24" className="size-4" aria-hidden="true"><path fill="#4169E1" d={siPostgresql.path} /></svg>
                  Postgres
                </span>
              </RailRow>
              <RailRow label="Extensions">{d.extensions.length ? d.extensions.map(extLabel).join(', ') : 'None'}</RailRow>
              <RailRow label="Your backend">
                Gets <span className="font-mono text-[13px]">DATABASE_URL</span>
              </RailRow>
            </dl>
          </section>
        ) : null}

        <section aria-labelledby="db-cache" className="flex flex-col">
          <h2 id="db-cache" className="m-0 mb-1.5 text-[12px] font-medium text-faint">
            Cache
          </h2>
          <dl className="m-0">
            <RailRow label="Valkey">{c ? (c.present === false ? <span className="text-destructive">Missing on server</span> : `${c.clients ?? 0} clients`) : 'None yet'}</RailRow>
            {c ? (
              <RailRow label="Keys under" mono>
                {c.key_prefix}
              </RailRow>
            ) : null}
            <RailRow label="Apps get">
              <span className="font-mono text-[13px]">{c ? 'FLOOR_CACHE_URL' : '—'}</span>
            </RailRow>
          </dl>
        </section>

        <section aria-labelledby="db-backups" className="flex flex-col">
          <h2 id="db-backups" className="m-0 mb-1.5 text-[12px] font-medium text-faint">
            Backups
          </h2>
          <p className="m-0 text-muted-foreground">
            Backed up with the rest of Floor, every night. <Link to={paths.backups}>See backups</Link>
          </p>
        </section>

        {d ? (
          <section className="flex flex-col gap-2">
            <h2 className="m-0 text-[12px] font-medium text-faint">Danger zone</h2>
            <p className="m-0 text-muted-foreground">Rotating gives running deploys the new password on their next restart.</p>
            <div className="mt-1 flex flex-wrap gap-2">
              <Button size="sm" variant="secondary" onClick={() => onAsk({ kind: 'database', action: 'rotate', slug })}>
                Rotate password
              </Button>
              <Button size="sm" variant="danger-outline" onClick={() => onAsk({ kind: 'database', action: 'delete', slug })}>
                Delete database
              </Button>
            </div>
          </section>
        ) : null}
      </aside>

      {server.data ? (
        <>
          <CreateDatabaseDialog
            open={creating}
            onOpenChange={setCreating}
            extensions={server.data.extensions}
            taken={server.data.databases.map((x) => x.project)}
            onCreated={(x) => onShow({ kind: 'database', slug: x.project })}
          />
          <EditDatabaseDialog db={editing ? d : null} onOpenChange={(o) => !o && setEditing(false)} extensions={server.data.extensions} />
        </>
      ) : null}
      {dialogs}
    </div>
  )
}

function RailRow({ label, children, mono }: { label: string; children: React.ReactNode; mono?: boolean }) {
  return (
    <div className="flex min-h-8 items-baseline gap-3 py-1">
      <dt className="w-[96px] shrink-0 text-muted-foreground">{label}</dt>
      <dd className={`m-0 min-w-0 [overflow-wrap:anywhere] text-foreground ${mono ? 'font-mono text-[13px]' : ''}`}>{children}</dd>
    </div>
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
