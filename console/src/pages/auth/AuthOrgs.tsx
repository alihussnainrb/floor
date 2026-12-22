import { ArrowRightIcon, Building2Icon, EllipsisIcon, PlusIcon, SettingsIcon } from 'lucide-react'
import { useState } from 'react'
import { Link, useNavigate } from 'react-router'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { EmptyState } from '@/components/layout/EmptyState'
import { LoadError } from '@/components/layout/LoadError'
import { PageHeader } from '@/components/layout/PageHeader'
import { SectionTabs } from '@/components/layout/SectionTabs'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent } from '@/components/ui/card'
import { Combobox } from '@/components/ui/combobox'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { Field, Input } from '@/components/ui/input'
import { SearchInput } from '@/components/ui/search-input'
import { Stat, Stats } from '@/components/ui/stats'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { toast } from '@/components/ui/toast'
import { PageSkeleton, Skeleton, SkeletonRows } from '@/components/ui/skeleton'
import { type AuthEvent, type AuthOrgSummary, errorMessage } from '@/lib/api'
import { paths } from '@/lib/paths'
import {
  useAuthEvents,
  useAuthOrgStats,
  useAuthOrgs,
  useAuthSettings,
  useAuthUsers,
  useCreateAuthOrg,
  useDeleteAuthOrg,
} from '@/lib/queries'
import { useScopedProject } from '@/lib/scope'
import { formatDate, formatWhen, plural } from '@/lib/utils'

import { OrgAvatar, PersonChip } from './orgs-shared'
import { nounOf } from './orgs-words'

/** The tabs over Organizations and its settings. */
export function OrgTabs({ slug, total, many }: { slug: string; total?: number; many: string }) {
  return (
    <SectionTabs
      label={many}
      tabs={[
        { to: paths.authOrgs(slug), label: many, end: true, count: total },
        { to: paths.authOrgSettings(slug), label: 'Settings' },
      ]}
    />
  )
}

function NewOrgDialog({ slug, noun, open, onOpenChange }: { slug: string; noun: ReturnType<typeof nounOf>; open: boolean; onOpenChange: (o: boolean) => void }) {
  const create = useCreateAuthOrg(slug)
  const [find, setFind] = useState('')
  const users = useAuthUsers(slug, { status: 'active', q: find })
  const navigate = useNavigate()
  const [name, setName] = useState('')
  const [orgSlug, setOrgSlug] = useState('')
  const [owner, setOwner] = useState('')
  const reset = () => {
    setName('')
    setOrgSlug('')
    setOwner('')
    create.reset()
  }
  return (
    <Dialog
      open={open}
      onOpenChange={(o) => {
        if (!o) reset()
        onOpenChange(o)
      }}
    >
      <DialogContent>
        <DialogHeader>
          <DialogTitle>New {noun.one}</DialogTitle>
          <DialogDescription>The owner gets the creator role. Leave it empty to add people after.</DialogDescription>
        </DialogHeader>
        <form
          id="ao-new"
          className="flex flex-col gap-3"
          onSubmit={async (e) => {
            e.preventDefault()
            const o = await create
              .mutateAsync({ name: name.trim(), slug: orgSlug.trim() || undefined, owner: owner || undefined })
              .catch(() => null)
            if (!o) return
            toast.success(`${o.name} is made`)
            onOpenChange(false)
            reset()
            navigate(paths.authOrg(slug, o))
          }}
        >
          <Field label="Name" htmlFor="ao-name">
            <Input id="ao-name" value={name} onChange={(e) => setName(e.target.value)} placeholder="Gulberg Residency" autoComplete="off" required />
          </Field>
          <Field label="Slug" htmlFor="ao-slug" hint="Made from the name when left empty">
            <Input id="ao-slug" value={orgSlug} onChange={(e) => setOrgSlug(e.target.value)} placeholder="gulberg-residency" autoComplete="off" />
          </Field>
          <Field label="Owner" htmlFor="ao-owner">
            <Combobox
              id="ao-owner"
              value={owner}
              onValueChange={setOwner}
              onSearch={setFind}
              placeholder="Nobody yet. Find someone by name or email"
              empty="Nobody matches."
              options={(users.data?.users ?? []).map((u) => {
                const label = u.name || u.email || u.username || u.phone || u.id
                return { value: u.id, label, hint: [u.email, u.username, u.phone].find((x) => x && x !== label) ?? undefined }
              })}
            />
          </Field>
          {create.error ? (
            <p className="m-0 text-[14px] text-destructive" role="alert">
              {errorMessage(create.error)}
            </p>
          ) : null}
        </form>
        <DialogFooter>
          <Button variant="secondary" onClick={() => onOpenChange(false)}>
            Cancel
          </Button>
          <Button type="submit" form="ao-new" disabled={create.isPending || !name.trim()}>
            {create.isPending ? 'Making…' : `Make ${noun.one}`}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

const EVENT_WORDS: Record<string, string> = {
  org_created: 'made',
  org_deleted: 'deleted',
  org_invited: 'invited',
  org_joined: 'joined',
  org_left: 'left',
  org_removed: 'removed from',
  org_domain_verified: 'verified',
}

function Activity({ events }: { events: AuthEvent[] }) {
  const orgEvents = events.filter((e) => e.kind.startsWith('org_')).slice(0, 6)
  return (
    <section className="flex flex-col gap-3">
      <h2 className="m-0 text-[12px] font-medium text-faint">Recent activity</h2>
      {orgEvents.length === 0 ? (
        <p className="m-0 text-muted-foreground">Making, joining and leaving shows here.</p>
      ) : (
        <ol className="m-0 flex list-none flex-col gap-3.5 p-0">
          {orgEvents.map((e) => (
            <li key={e.id} className="flex gap-3">
              <span
                aria-hidden="true"
                className={`mt-[7px] size-2 shrink-0 rounded-full ${e.kind === 'org_left' || e.kind === 'org_removed' || e.kind === 'org_deleted' ? 'bg-faint' : 'bg-success'}`}
              />
              <div className="min-w-0">
                <div className="text-heading">
                  <span className="text-muted-foreground">{(EVENT_WORDS[e.kind] ?? e.kind.replace('org_', '')).replace(/^./, (c) => c.toUpperCase())}</span> {e.detail}
                </div>
                <div className="text-[13px] text-muted-foreground">{formatWhen(e.at)}</div>
              </div>
            </li>
          ))}
        </ol>
      )}
    </section>
  )
}

function OrgRow({ slug, o, onDelete }: { slug: string; o: AuthOrgSummary; onDelete: () => void }) {
  const domain = o.domains[0]
  const to = paths.authOrg(slug, o)
  return (
    <TableRow>
      <TableCell>
        <Link to={to} className="flex items-center gap-3 text-foreground no-underline">
          <OrgAvatar name={o.name} slug={o.slug} image={o.image_url} />
          <span className="flex min-w-0 flex-col">
            <span className="truncate font-medium text-ink">{o.name}</span>
            <span className="truncate font-mono text-[12px] text-faint">{o.slug}</span>
          </span>
        </Link>
      </TableCell>
      <TableCell data-suffix={o.members === 1 ? 'member' : 'members'} className="tabular-nums">
        {o.members.toLocaleString('en-GB')}
      </TableCell>
      <TableCell data-minor>
        {o.admins.length ? (
          <span className="flex -space-x-1.5" title={o.admins.map((a) => a.name || a.email).join(', ')}>
            {o.admins.map((a) => (
              <PersonChip key={a.id} name={a.name || a.email || '?'} />
            ))}
            <span className="sr-only">{o.admins.map((a) => a.name || a.email).join(', ')}</span>
          </span>
        ) : (
          <span className="text-[13px] text-faint">Nobody</span>
        )}
      </TableCell>
      <TableCell>
        {domain ? (
          <span className="flex flex-wrap items-center gap-x-2 gap-y-1">
            <span className="font-mono text-[12.5px] text-ink">{domain.domain}</span>
            {!domain.verified ? (
              <Badge tone="neutral">Unverified</Badge>
            ) : domain.enrollment === 'auto_invite' ? (
              <Badge tone="success">Auto-invite</Badge>
            ) : null}
            {o.domains.length > 1 ? <span className="text-[12px] text-faint">+{o.domains.length - 1}</span> : null}
          </span>
        ) : (
          '—'
        )}
      </TableCell>
      <TableCell data-minor className="whitespace-nowrap text-muted-foreground">{formatDate(o.created_at)}</TableCell>
      <TableCell data-actions className="text-right">
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <Button variant="ghost" size="icon" aria-label={`More for ${o.name}`}>
              <EllipsisIcon className="size-4" aria-hidden="true" />
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end">
            <DropdownMenuItem asChild>
              <Link to={to}>Open</Link>
            </DropdownMenuItem>
            <DropdownMenuItem onSelect={() => void navigator.clipboard.writeText(o.id).then(() => toast.success('ID copied'))}>Copy ID</DropdownMenuItem>
            <DropdownMenuSeparator />
            <DropdownMenuItem className="text-destructive" onSelect={onDelete}>
              Delete
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
      </TableCell>
    </TableRow>
  )
}

/** Auth › Organizations: the project's customers' organizations. */
export function AuthOrgs() {
  const { project, loading } = useScopedProject()
  const slug = project?.slug ?? ''
  const settings = useAuthSettings(slug)
  const [q, setQ] = useState('')
  const [pages, setPages] = useState<string[]>([])
  const before = pages.at(-1)
  const orgs = useAuthOrgs(slug, { q, before })
  const stats = useAuthOrgStats(slug)
  const events = useAuthEvents(slug)
  const del = useDeleteAuthOrg(slug)
  const [making, setMaking] = useState(false)
  const [deleting, setDeleting] = useState<AuthOrgSummary | null>(null)
  if (loading || !project) return <PageSkeleton />
  const noun = nounOf(settings.data?.orgs)
  const on = settings.data?.orgs.on ?? false
  const s = stats.data
  const num = (n?: number) => (n == null ? '—' : n.toLocaleString('en-GB'))
  const none = orgs.isSuccess && orgs.data.orgs.length === 0 && !q && !before
  const roleTotal = (s?.roles ?? []).reduce((n, r) => n + r.members, 0)
  const ROLE_COLOURS = ['var(--success)', 'var(--subtle)', 'var(--info)', 'var(--warning)', 'var(--faint)']

  return (
    <div className="flex flex-col gap-6">
      <PageHeader
        title={noun.Many}
        description={`The customers that use ${project.name}. A person can belong to several, with a role in each.`}
        actions={
          <>
            <Button variant="secondary" asChild>
              <Link to={paths.authOrgSettings(slug)}>
                <SettingsIcon className="size-4" aria-hidden="true" />
                Settings
              </Link>
            </Button>
            {none ? null : (
              <Button onClick={() => setMaking(true)}>
                <PlusIcon className="size-4" aria-hidden="true" />
                New {noun.one}
              </Button>
            )}
          </>
        }
      />
    <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
      <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-5">
      {settings.data && !on ? (
        <Card>
          <CardContent className="flex flex-wrap items-center gap-3.5">
            <span className="flex size-9 shrink-0 items-center justify-center rounded-lg border border-border bg-active">
              <Building2Icon className="size-4 text-ink" aria-hidden="true" />
            </span>
            <div className="flex min-w-[240px] flex-1 flex-col gap-0.5">
              <span className="font-medium text-heading">{noun.Many} are off</span>
              <span className="text-[13px] text-muted-foreground">
                Your app can&apos;t see them and tokens don&apos;t carry one. You can set up roles and make {noun.many} here first.
              </span>
            </div>
            <Button variant="secondary" asChild>
              <Link to={paths.authOrgSettings(slug)}>Turn them on</Link>
            </Button>
          </CardContent>
        </Card>
      ) : null}

      {none ? (
        <EmptyState
          icon={Building2Icon}
          title={`No ${noun.many} yet`}
          action={
            <Button onClick={() => setMaking(true)}>
              <PlusIcon className="size-4" aria-hidden="true" />
              New {noun.one}
            </Button>
          }
        >
          People make their own from your app, or you make one here and give it an owner.
        </EmptyState>
      ) : (
        <>
          <Stats label={`${noun.One} numbers`}>
            <Stat label={noun.Many} value={num(s?.orgs)} foot={!s ? '\u00a0' : s.made_this_week ? `${num(s.made_this_week)} made this week` : 'None made this week'} />
            <Stat label="Memberships" value={num(s?.memberships)} foot={!s ? '\u00a0' : s.in_several ? `${plural(s.in_several, 'person is', 'people are')} in several` : 'Everyone is in one'} />
            <Stat label="Pending invitations" value={num(s?.pending_invitations)} foot={s ? 'Waiting for a yes' : '\u00a0'} />
            <Stat label="Verified domains" value={num(s?.verified_domains)} foot={s ? 'Proved by a code' : '\u00a0'} />
          </Stats>

          <Card className="min-w-0 gap-0 overflow-hidden p-0">
            <div className="flex flex-wrap items-center gap-2 border-b border-divider px-4 py-3">
              <SearchInput
                aria-label={`Search ${noun.many}`}
                placeholder="Name, slug or domain"
                value={q}
                onChange={(e) => {
                  setQ(e.target.value)
                  setPages([])
                }}
              />
              <span className="ml-auto text-[13px] text-muted-foreground tabular-nums">{orgs.data ? plural(orgs.data.total, noun.one, noun.many) : ''}</span>
            </div>
            {orgs.isLoadingError ? (
              <LoadError error={orgs.error} what={`the ${noun.many}`} />
            ) : orgs.isPending ? (
              <SkeletonRows rows={5} />
            ) : orgs.data.orgs.length === 0 ? (
              <p className="m-0 px-4 py-4 text-subtle">{q ? `No ${noun.one} matches “${q}”.` : `No more ${noun.many}.`}</p>
            ) : (
              <>
                <Table stackBelow={640} stack="lines">
                  <TableHeader>
                    <TableRow>
                      <TableHead>{noun.One}</TableHead>
                      <TableHead>Members</TableHead>
                      <TableHead>Admins</TableHead>
                      <TableHead>Domain</TableHead>
                      <TableHead>Created</TableHead>
                      <TableHead>
                        <span className="sr-only">Actions</span>
                      </TableHead>
                    </TableRow>
                  </TableHeader>
                  <TableBody>
                    {orgs.data.orgs.map((o) => (
                      <OrgRow key={o.id} slug={slug} o={o} onDelete={() => setDeleting(o)} />
                    ))}
                  </TableBody>
                </Table>
                {pages.length || orgs.data.next ? (
                <div className="flex items-center justify-between gap-3 border-t border-divider px-4 py-2.5">
                  <span className="text-[13px] text-muted-foreground">Newest first</span>
                  <div className="flex gap-2">
                    <Button variant="secondary" size="sm" disabled={pages.length === 0} onClick={() => setPages((p) => p.slice(0, -1))}>
                      Previous
                    </Button>
                    <Button
                      variant="secondary"
                      size="sm"
                      disabled={!orgs.data.next}
                      onClick={() => orgs.data.next && setPages((p) => [...p, orgs.data.next as string])}
                    >
                      Next
                    </Button>
                  </div>
                </div>
                ) : null}
              </>
            )}
          </Card>
        </>
      )}

      </div>

      <aside className="rail">
        <section className="flex flex-col gap-2">
          <div className="flex items-baseline justify-between gap-3">
            <h2 className="m-0 text-[12px] font-medium text-faint">Roles in use</h2>
            <Link to={paths.authRoles(slug)} className="flex items-center gap-1 text-[13px] text-muted-foreground no-underline hover:text-ink">
              Edit roles <ArrowRightIcon className="size-3.5" aria-hidden="true" />
            </Link>
          </div>
          {roleTotal > 0 ? (
            <div className="flex h-1.5 gap-0.5 overflow-hidden rounded-full" aria-hidden="true">
              {(s?.roles ?? []).map((r, i) => (
                <span key={r.role} style={{ flexGrow: r.members, background: ROLE_COLOURS[i % ROLE_COLOURS.length] }} />
              ))}
            </div>
          ) : null}
          {!s ? (
            stats.isPending ? <Skeleton className="h-4 w-40" /> : <p className="m-0 text-muted-foreground">Couldn&apos;t load them.</p>
          ) : s.roles.length === 0 ? (
            <p className="m-0 text-muted-foreground">Nobody holds a role yet.</p>
          ) : (
            <dl className="m-0">
              {(s?.roles ?? []).map((r, i) => (
                <div key={r.role} className="flex min-h-8 items-baseline gap-3 py-1">
                  <dt className="flex w-[120px] shrink-0 items-center gap-2 text-muted-foreground">
                    <span aria-hidden="true" className="size-2 rounded-sm" style={{ background: ROLE_COLOURS[i % ROLE_COLOURS.length] }} />
                    {r.role.charAt(0).toUpperCase() + r.role.slice(1)}
                  </dt>
                  <dd className="m-0 text-foreground tabular-nums">
                    {r.members.toLocaleString('en-GB')} {r.members === 1 ? 'person' : 'people'}
                  </dd>
                </div>
              ))}
            </dl>
          )}
        </section>
        {events.data ? <Activity events={events.data} /> : null}
      </aside>

      <NewOrgDialog slug={slug} noun={noun} open={making} onOpenChange={setMaking} />
      <ConfirmDialog
        open={!!deleting}
        onOpenChange={(o) => (o ? null : setDeleting(null))}
        title={`Delete ${deleting?.name ?? `this ${noun.one}`}?`}
        description={`Its ${deleting?.members ?? 0} memberships, invitations and domains go, and it leaves everyone's sessions. People's accounts stay.`}
        confirmLabel="Delete"
        typeToConfirm={deleting?.slug}
        onConfirm={async () => {
          if (deleting) await del.mutateAsync(deleting.id)
          setDeleting(null)
        }}
      />
    </div>
    </div>
  )
}
