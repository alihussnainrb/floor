import { useQuery } from '@tanstack/react-query'
import { siPostgresql } from 'simple-icons'
import { CodeIcon, DatabaseIcon, EllipsisIcon, PlugIcon, PlusIcon, SearchIcon } from 'lucide-react'
import { useState } from 'react'
import type * as React from 'react'
import { Link, useNavigate } from 'react-router'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { BackupsCard } from '@/components/data/BackupsCard'
import { ConnectionDialog } from '@/components/data/ConnectionDialog'
import { CreateCacheDialog } from '@/components/data/CreateCacheDialog'
import { CreateDatabaseDialog, EditDatabaseDialog } from '@/components/data/DatabaseDialogs'
import { IngestCard } from '@/components/data/IngestCard'
import { KvBrowserDialog } from '@/components/data/KvBrowserDialog'
import { projectColor } from '@/components/ProjectAvatar'
import { EmptyState } from '@/components/layout/EmptyState'
import { LoadError, LoadErrorCard } from '@/components/layout/LoadError'
import { RailRow, RailSection } from '@/components/layout/Rail'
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
import { api, type Connection, type Database } from '@/lib/api'
import { PageHeader } from '@/components/layout/PageHeader'
import { Skeleton, SkeletonRows } from '@/components/ui/skeleton'
import { Stat, Stats } from '@/components/ui/stats'
import {
  useCacheServer,
  useKvNamespaces,
  useKvPrefixes,
  useDatabaseServer,
  useProject,
  useProjectData,
  useDeleteCache,
  useDeleteDatabase,
  useRotateCachePassword,
  useRotateDatabasePassword,
  useSuperAdmin,
} from '@/lib/queries'
import { paths } from '@/lib/paths'
import { useProjectSlug } from '@/lib/scope'
import { formatAgo, formatBytes, plural, splitBytes } from '@/lib/utils'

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
      {server.isLoadingError ? (
        <LoadError error={server.error} what="the databases" />
      ) : !s ? (
        <SkeletonRows />
      ) : (
        <>
          {!s.reachable ? (
            <div className="px-4 pb-3">
              <Alert tone="danger">
                Floor can&apos;t reach the database server at <span className="font-mono">{s.host}</span>
                {s.error ? `: ${s.error}` : '.'}
              </Alert>
            </div>
          ) : null}
          {scoped && databases.length === 0 ? (
            <p className="m-0 px-4 pb-5 text-[14px] text-subtle">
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
            <p className="m-0 border-t border-divider px-4 py-3 text-[14px] text-subtle">
              Backed up with the rest of Floor. See <Link to={paths.backups}>Backups</Link>.
            </p>
          ) : null}
          {!scoped && databases.length === 0 ? (
            <p className="m-0 border-t border-divider px-4 py-4 text-[14px] text-subtle">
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

/** A project's durable keys, by how they start. */
function KvCard({ slug }: { slug: string }) {
  const usage = useKvNamespaces()
  const prefixes = useKvPrefixes(slug)
  // Each opening is a fresh browser, starting at the row it was opened from.
  const [browsing, setBrowsing] = useState<{ n: number; start: string; open: boolean }>({ n: 0, start: '', open: false })
  const browse = (start: string) => setBrowsing((b) => ({ n: b.n + 1, start, open: true }))
  const u = usage.data?.find((n) => n.project === slug)
  const list = prefixes.data ?? []

  return (
    <Card aria-labelledby="db-kv" className="gap-0 overflow-hidden p-0">
      <CardHeader className="border-b border-divider">
        <div>
          <CardTitle id="db-kv">Key-value</CardTitle>
          <p className="m-0 mt-0.5 text-[13.5px] text-muted-foreground">
            {u?.keys
              ? `${plural(u.keys, 'key')} · ${formatBytes(u.bytes)}, kept in Postgres${u.reads_per_minute ? ` · ${u.reads_per_minute.toLocaleString('en-GB')} reads a minute` : ''}`
              : 'Small values your backend keeps, in Postgres'}
          </p>
        </div>
        {list.length ? (
          <Button size="sm" variant="secondary" onClick={() => browse('')}>
            <SearchIcon aria-hidden="true" />
            Browse keys
          </Button>
        ) : null}
      </CardHeader>
      {prefixes.isLoadingError ? (
        <LoadError error={prefixes.error} what="the keys" />
      ) : prefixes.isPending ? (
        <SkeletonRows rows={3} />
      ) : list.length === 0 ? (
        <p className="m-0 px-4 py-4 text-[14px] text-subtle">
          No keys yet. Your backend writes one with <span className="font-mono text-[13px]">cx.kv_put</span>.
        </p>
      ) : (
        <Table stackBelow={520} stack="lines" className="text-[14px]">
          <TableHeader>
            <tr>
              <TableHead>Keys starting with</TableHead>
              <TableHead className="text-right">Keys</TableHead>
              <TableHead className="text-right">Size</TableHead>
              <TableHead className="text-right">Expire</TableHead>
            </tr>
          </TableHeader>
          <TableBody>
            {list.map((p) => (
              <TableRow key={p.prefix || '-'} className="cursor-pointer" onClick={() => browse(p.prefix)}>
                <TableCell>
                  <button type="button" className="cursor-pointer text-left font-mono text-[13px] text-heading">
                    {p.prefix || 'Anything else'}
                  </button>
                </TableCell>
                <TableCell data-suffix={p.keys === 1 ? 'key' : 'keys'} className="text-right tabular-nums">
                  {p.keys.toLocaleString('en-GB')}
                </TableCell>
                <TableCell className="text-right tabular-nums">{formatBytes(p.bytes)}</TableCell>
                <TableCell className="text-right whitespace-nowrap text-muted-foreground">
                  {p.expiring === 0 ? 'Never' : p.expiring === p.keys ? 'All of them' : `${p.expiring.toLocaleString('en-GB')} of them`}
                </TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      )}
      <KvBrowserDialog key={browsing.n} slug={browsing.open ? slug : null} start={browsing.start} onOpenChange={(open) => setBrowsing((b) => ({ ...b, open }))} />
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
  const navigate = useNavigate()
  const { onShow, onAsk, dialogs } = useRowActions()
  const { db, cache } = useProjectData(slug)
  const server = useDatabaseServer()
  const project = useProject(slug).data
  const d = db.data && 'name' in db.data ? db.data : null
  const schema = useQuery({ queryKey: ['sql', slug, 'schema'], queryFn: () => api.sqlSchema(slug), enabled: !!d })
  const [creating, setCreating] = useState(false)
  const [editing, setEditing] = useState(false)
  const [addingCache, setAddingCache] = useState(false)
  const operator = useSuperAdmin() === true
  const caches = useCacheServer().data
  const usage = useKvNamespaces().data?.find((n) => n.project === slug)
  const tables = [...(schema.data ?? [])].filter((t) => t.kind === 'table').sort((a, b) => (b.size_bytes ?? 0) - (a.size_bytes ?? 0))
  const c = cache.data && 'username' in cache.data ? cache.data : null
  const size = splitBytes(d?.size_bytes ?? null)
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
          <Skeleton className="h-24 rounded-xl" />
        ) : db.isLoadingError ? (
          <LoadErrorCard error={db.error} what="the database" />
        ) : !d ? (
          <EmptyState
            icon={DatabaseIcon}
            title="No database yet"
            action={
              <Button onClick={() => setCreating(true)} disabled={!server.data?.reachable}>
                <PlusIcon aria-hidden="true" />
                Create database
              </Button>
            }
          >
            Create one when the product is ready to move to Floor. Your backend gets it as <span className="font-mono text-[13px]">DATABASE_URL</span> on its next deploy.
          </EmptyState>
        ) : (
          <>
            {d.present === false ? <Alert tone="danger">Floor has a record of this database but it's gone from the server.</Alert> : null}
            <Stats label="Database numbers">
              <Stat label="Database size" value={size.value} unit={size.unit} foot={schema.data ? plural(tables.length, 'table') : 'Counting tables…'} />
              <Stat label="Connections" value={d.connections ?? '—'} unit={`of ${d.connection_limit}`} foot="Open right now" />
              <Stat
                label="Rows"
                value={schema.data ? compact(tables.reduce((n, t) => n + Math.max(0, t.rows_estimate ?? 0), 0)) : '—'}
                foot="Estimated, all tables"
              />
              <Stat label="Keys" value={usage ? compact(usage.keys) : '—'} foot={usage ? `${formatBytes(usage.bytes)} of key-value` : 'Key-value'} />
            </Stats>

            <Card aria-labelledby="db-tables" className="gap-0 overflow-hidden p-0">
              <CardHeader className="border-b border-divider">
                <CardTitle id="db-tables">Biggest tables</CardTitle>
                {tables.length > 6 ? (
                  <Link to={paths.sql(slug)} className="text-[13.5px] text-muted-foreground no-underline hover:text-ink">
                    All {tables.length} tables
                  </Link>
                ) : tables.length ? (
                  <span className="text-[13px] text-muted-foreground">{plural(tables.length, 'table')}</span>
                ) : null}
              </CardHeader>
              {schema.isPending ? (
                <SkeletonRows rows={5} />
              ) : schema.isLoadingError ? (
                <LoadError error={schema.error} what="the tables" />
              ) : tables.length === 0 ? (
                <p className="m-0 px-4 py-4 text-subtle">No tables yet. Your backend's migrations make them, or start one in the SQL editor.</p>
              ) : (
                <Table stackBelow={560} stack="lines" className="text-[14px]">
                  <TableHeader>
                    <tr>
                      <TableHead>Table</TableHead>
                      <TableHead className="text-right">Rows</TableHead>
                      <TableHead className="text-right">Size</TableHead>
                      <TableHead className="text-right">Of the database</TableHead>
                    </tr>
                  </TableHeader>
                  <TableBody>
                    {tables.slice(0, 6).map((t) => {
                      const name = t.schema === 'public' ? t.name : `${t.schema}.${t.name}`
                      const share = d.size_bytes && t.size_bytes ? (t.size_bytes / d.size_bytes) * 100 : 0
                      return (
                        <TableRow key={name} className="cursor-pointer" onClick={() => navigate(paths.sqlTable(slug, name))}>
                          <TableCell>
                            <Link to={paths.sqlTable(slug, name)} onClick={(e) => e.stopPropagation()} className="font-mono text-[13px] text-heading no-underline">
                              {name}
                            </Link>
                          </TableCell>
                          <TableCell data-suffix="rows" className="text-right tabular-nums">
                            {t.rows_estimate == null || t.rows_estimate < 0 ? '—' : t.rows_estimate.toLocaleString('en-GB')}
                          </TableCell>
                          <TableCell className="text-right tabular-nums">{t.size_bytes == null ? '—' : formatBytes(t.size_bytes)}</TableCell>
                          <TableCell className="text-right text-muted-foreground tabular-nums">{t.size_bytes == null ? '—' : share < 1 ? 'Under 1%' : `${Math.round(share)}%`}</TableCell>
                        </TableRow>
                      )
                    })}
                  </TableBody>
                </Table>
              )}
            </Card>
          </>
        )}

        <KvCard slug={slug} />
        {d ? <IngestCard /> : null}
      </div>

      <aside aria-label="About this project's data" className="rail">
        {d ? (
          <RailSection
            title="Database"
            action={
              <button type="button" onClick={() => setEditing(true)} className="cursor-pointer text-[12.5px] text-muted-foreground hover:text-ink">
                Edit
              </button>
            }
          >
            <dl className="m-0">
              <RailRow label="Database" mono>{d.name}</RailRow>
              <RailRow label="Role" mono>{d.role}</RailRow>
              <RailRow label="Engine">
                <svg viewBox="0 0 24 24" className="mr-1.5 inline-block size-4 align-[-3px]" aria-hidden="true"><path fill="#4169E1" d={siPostgresql.path} /></svg>
                Postgres
              </RailRow>
              <RailRow label="Extensions">{d.extensions.length ? d.extensions.map(extLabel).join(', ') : 'None'}</RailRow>
              <RailRow label="Your backend">
                Gets <span className="font-mono text-[13px]">DATABASE_URL</span>
              </RailRow>
            </dl>
          </RailSection>
        ) : null}

        <RailSection
          title="Cache"
          action={
            c ? (
              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <button type="button" className="cursor-pointer text-[12.5px] text-muted-foreground hover:text-ink">
                    Manage
                  </button>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="end">
                  <DropdownMenuItem onSelect={() => onShow({ kind: 'cache', slug })}>Connection details</DropdownMenuItem>
                  <DropdownMenuItem onSelect={() => onAsk({ kind: 'cache', action: 'rotate', slug })}>Rotate password…</DropdownMenuItem>
                  <DropdownMenuSeparator />
                  <DropdownMenuItem tone="danger" onSelect={() => onAsk({ kind: 'cache', action: 'delete', slug })}>
                    Delete cache…
                  </DropdownMenuItem>
                </DropdownMenuContent>
              </DropdownMenu>
            ) : null
          }
        >
          {c ? (
            <dl className="m-0">
              <RailRow label="Valkey">{c.present === false ? <span className="text-warning">Being restored</span> : plural(c.clients ?? 0, 'client')}</RailRow>
              <RailRow label="Cached">{usage?.cached_keys == null ? '—' : plural(usage.cached_keys, 'key')}</RailRow>
              <RailRow label="Keys under" mono>
                {c.key_prefix}
              </RailRow>
              <RailRow label="Your backend">
                Gets <span className="font-mono text-[13px]">FLOOR_CACHE_URL</span>
              </RailRow>
            </dl>
          ) : cache.isPending ? (
            <Skeleton className="my-2 h-3 w-40" />
          ) : cache.isLoadingError ? (
            <p className="m-0 text-muted-foreground">Couldn&apos;t load it.</p>
          ) : (
            <>
              <p className="m-0 text-muted-foreground">A Valkey of its own, for what can be lost: sessions, counters, rendered pages.</p>
              {caches?.configured ? (
                <Button size="sm" variant="secondary" className="mt-3" disabled={!caches.reachable} onClick={() => setAddingCache(true)}>
                  <PlusIcon aria-hidden="true" />
                  Add a cache
                </Button>
              ) : null}
            </>
          )}
        </RailSection>

        <RailSection title="Backups" link={operator ? { to: paths.backups, label: 'See backups' } : undefined}>
          <p className="m-0 text-muted-foreground">Backed up with the rest of Floor, every night.</p>
        </RailSection>

        {d ? (
          <RailSection title="Password">
            <p className="m-0 text-muted-foreground">
              {d.password_rotated_at ? `Changed ${formatAgo(d.password_rotated_at)}.` : "Hasn't changed since the database was made."} After a change, functions get the new one right away, and other running deploys when they restart.
            </p>
            <div className="mt-3 flex flex-wrap gap-2">
              <Button size="sm" variant="secondary" onClick={() => onAsk({ kind: 'database', action: 'rotate', slug })}>
                Rotate password
              </Button>
              <Button size="sm" variant="danger-outline" onClick={() => onAsk({ kind: 'database', action: 'delete', slug })}>
                Delete database
              </Button>
            </div>
          </RailSection>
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
      {caches ? (
        <CreateCacheDialog
          open={addingCache}
          onOpenChange={setAddingCache}
          taken={caches.caches.map((x) => x.project)}
          onCreated={(x) => onShow({ kind: 'cache', slug: x })}
        />
      ) : null}
      {dialogs}
    </div>
  )
}

const compact = (n: number) => (n < 10_000 ? n.toLocaleString('en-GB') : new Intl.NumberFormat('en-GB', { notation: 'compact' }).format(n))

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
