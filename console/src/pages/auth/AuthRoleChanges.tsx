import { GitCommitHorizontalIcon, HistoryIcon, Undo2Icon } from 'lucide-react'
import { useState } from 'react'
import { Link } from 'react-router'

import { EmptyState } from '@/components/layout/EmptyState'
import { LoadError } from '@/components/layout/LoadError'
import { RailSection } from '@/components/layout/Rail'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { SearchInput } from '@/components/ui/search-input'
import { Select } from '@/components/ui/select'
import { SkeletonRows } from '@/components/ui/skeleton'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import type { AuthRoleChange, AuthRoles, AuthSettings, Project } from '@/lib/api'
import { usePaneCrumb } from '@/lib/crumb'
import { paths } from '@/lib/paths'
import { useAuthRoleChanges } from '@/lib/queries'
import { cn, plural } from '@/lib/utils'

import { WithRoles } from './AuthRoles'
import { PersonChip } from './orgs-shared'
import { actorOf, changedAt, isSystem, nounOf, reached, releaseName, sourceOf } from './orgs-words'
import { RolesHeader, Steps, UndoDialog } from './role-parts'
import { SourceSection } from './role-source'

const PAGE = 20
const DEPLOYS = 'deploys'
const PEOPLE = 'people'
/** How many floord keeps in its answer. */
const LATEST = 200

/** Roles and permissions › Changes: what was given and taken, by whom, each with Undo. */
export function AuthRoleChanges() {
  usePaneCrumb('Changes')
  return (
    <WithRoles>
      {({ project, settings, roles }) => {
        const noun = nounOf(settings.orgs)
        return (
          <div className="flex flex-col gap-6">
            <RolesHeader project={project} settings={settings} roles={roles} />
            <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
              <div className="min-w-0 flex-[999_1_560px]">
                <Changes slug={project.slug} roles={roles} one={noun.One} />
              </div>
              <About project={project} settings={settings} roles={roles} />
            </div>
          </div>
        )
      }}
    </WithRoles>
  )
}

function About({ project, settings, roles }: { project: Project; settings: AuthSettings; roles: AuthRoles }) {
  const noun = nounOf(settings.orgs)
  const { decides } = sourceOf(roles)
  const strong = (t: string) => <b className="font-medium text-heading">{t}</b>
  return (
    <aside aria-label="About changes" className="rail">
      <RailSection title={decides ? 'Undoing a change' : 'How undo works'}>
        <Steps
          items={
            decides
              ? [
                  <>{strong('From a deploy:')} roll back to the deploy before it, or deploy a fix. The code is the record.</>,
                  <>{strong('From the console:')} Undo, as before. That’s only Floor permissions while code decides.</>,
                  <>{strong('From before code:')} the code replaced them, so there’s nothing to undo here.</>,
                ]
              : [
                  'Each role gets back what the change took, and loses what it gave.',
                  'Changes made after it stay as they are.',
                  'The undo is a change too, so it shows here.',
                ]
          }
        />
      </RailSection>
      <SourceSection project={project} settings={settings} roles={roles} />
      <RailSection title="When it takes effect">
        <p className="m-0 text-[13px] text-muted-foreground">
          {decides ? 'When the deploy goes live, or when you save. ' : ''}Running apps read the new permissions within about a minute. Nobody needs to
          sign in again.
        </p>
      </RailSection>
      <RailSection title="What's kept">
        <p className="m-0 text-[13px] text-muted-foreground">
          What {noun.one} roles may do, whoever changed it and from where. What app-wide roles may do is in your code, so its history is too.
        </p>
      </RailSection>
    </aside>
  )
}

function Changes({ slug, roles, one }: { slug: string; roles: AuthRoles; one: string }) {
  const changes = useAuthRoleChanges(slug)
  const [q, setQ] = useState('')
  const [role, setRole] = useState('')
  const [who, setWho] = useState('')
  const [page, setPage] = useState(0)
  const [undoing, setUndoing] = useState<AuthRoleChange | null>(null)
  const nameOf = (key: string) => roles.roles.find((r) => r.key === key)?.name ?? key
  const { decides } = sourceOf(roles)
  if (changes.isLoadingError || !changes.data) {
    return (
      <Card className="gap-0 overflow-hidden p-0">
        {changes.isLoadingError ? <LoadError error={changes.error} what="the changes" /> : <SkeletonRows />}
      </Card>
    )
  }
  const all = changes.data
  if (all.length === 0) {
    return (
      <EmptyState
        icon={HistoryIcon}
        title="No changes yet"
        action={
          <Button variant="secondary" asChild>
            <Link to={paths.authRoles(slug)} className="no-underline">
              {one} roles
            </Link>
          </Button>
        }
      >
        Each time a role&apos;s permissions are saved, it shows here with who did it, who it reached, and Undo.
      </EmptyState>
    )
  }
  const w = q.trim().toLowerCase()
  const found = all.filter(
    (c) =>
      (!role || c.roles.some((r) => r.role === role)) &&
      (!who || (who === DEPLOYS ? !!c.release : who === PEOPLE ? !c.release : `by:${actorOf(c.actor).name}` === who)) &&
      (!w ||
        [
          c.permission ?? '',
          c.release?.commit ?? '',
          c.release?.release ?? '',
          ...c.roles.flatMap((r) => [r.role, nameOf(r.role), ...r.gained, ...r.lost]),
        ].some((t) => t.toLowerCase().includes(w))),
  )
  const pages = Math.max(1, Math.ceil(found.length / PAGE))
  const at = Math.min(page, pages - 1)
  const changedRoles = [...new Set(all.flatMap((c) => c.roles.map((r) => r.role)))]
  const deploys = all.some((c) => c.release)
  const actors = [...new Set(all.map((c) => actorOf(c.actor).name))]
  // Another filter starts at its newest.
  const filter = (set: (v: string) => void) => (v: string) => {
    set(v)
    setPage(0)
  }
  return (
    <>
      <Card className="gap-0 overflow-hidden p-0">
        <div className="flex flex-wrap items-center gap-2 border-b border-divider px-4 py-3">
          <SearchInput
            aria-label="Search changes"
            placeholder="Search a role or permission"
            value={q}
            onChange={(e) => filter(setQ)(e.target.value)}
          />
          <Select
            aria-label="Role"
            pill
            value={role}
            onValueChange={filter(setRole)}
            options={[{ value: '', label: 'Every role' }, ...changedRoles.map((r) => ({ value: r, label: nameOf(r) }))]}
          />
          <Select
            aria-label="Who"
            pill
            value={who}
            onValueChange={filter(setWho)}
            options={[
              { value: '', label: deploys ? 'Deploys and people' : 'Anyone' },
              ...(deploys
                ? [
                    { value: DEPLOYS, label: 'Deploys' },
                    { value: PEOPLE, label: 'People' },
                  ]
                : []),
              ...actors.map((a) => ({ value: `by:${a}`, label: a })),
            ]}
          />
          <span className="ml-auto text-[13.5px] text-muted-foreground tabular-nums max-sm:hidden">{plural(found.length, 'change')}</span>
        </div>
        {found.length === 0 ? (
          <p className="m-0 px-4 py-4 text-[14px] text-subtle">No change matches.</p>
        ) : (
          <Table stack="lines" stackBelow={640} className="text-[14px]">
            <TableHeader>
              <TableRow>
                <TableHead>When</TableHead>
                <TableHead>Who</TableHead>
                <TableHead>What changed</TableHead>
                <TableHead className="text-right">People</TableHead>
                <TableHead>
                  <span className="sr-only">Undo</span>
                </TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {found.slice(at * PAGE, (at + 1) * PAGE).map((c) => {
                const by = actorOf(c.actor)
                const n = reached(c.roles)
                const undid = c.undo_of ? all.find((x) => x.id === c.undo_of) : undefined
                const note = c.permission
                  ? `${c.undo_of ? 'Brought back' : 'Deleted'} the permission ${c.permission}`
                  : c.undo_of
                    ? `Undid the change${undid ? ` from ${changedAt(undid.at).replace(/^(Today|Yesterday)/, (x) => x.toLowerCase())}` : ''}`
                    : c.release && c.roles.length === 0
                      ? 'Now set in code. Nothing changed: the code matched'
                      : null
                // While the code decides, only Floor's own permissions are the console's to put back.
                const codes = decides && (!!c.permission || c.roles.some((r) => [...r.gained, ...r.lost].some((k) => !isSystem(k))))
                return (
                  <TableRow key={c.id}>
                    <TableCell className="whitespace-nowrap text-muted-foreground">{changedAt(c.at)}</TableCell>
                    <TableCell className="max-w-[190px]">
                      {c.release ? (
                        <span className="flex items-center gap-2.5">
                          <span
                            aria-hidden="true"
                            className="grid size-6 shrink-0 place-items-center rounded-full border border-border text-muted-foreground stacked:hidden"
                          >
                            <GitCommitHorizontalIcon className="size-3.5" />
                          </span>
                          <span className="flex min-w-0 flex-col">
                            <Link
                              to={paths.deploy(slug, c.release.deployment)}
                              className="truncate font-mono text-[13px] text-heading no-underline hover:underline"
                            >
                              {releaseName(c.release)}
                            </Link>
                            <span className="truncate text-[13px] text-muted-foreground stacked:hidden" title={by.name}>
                              By {by.name}
                            </span>
                          </span>
                        </span>
                      ) : (
                        <span className="flex items-center gap-2.5">
                          <span className="stacked:hidden">
                            <PersonChip name={by.name} />
                          </span>
                          <span className="flex min-w-0 flex-col">
                            <span className="truncate text-heading stacked:text-muted-foreground" title={by.name}>
                              {by.name}
                            </span>
                            <span className="text-[13px] text-muted-foreground stacked:hidden">{by.from}</span>
                          </span>
                        </span>
                      )}
                    </TableCell>
                    <TableCell data-line>
                      <div className="flex flex-col gap-1.5">
                        {note ? <span className="text-[13.5px] [overflow-wrap:anywhere] text-muted-foreground">{note}</span> : null}
                        {c.roles.map((r) => (
                          <span key={r.role} className="flex flex-wrap items-center gap-1.5">
                            <span className="mr-1 font-medium text-heading">{nameOf(r.role)}</span>
                            {[...r.gained.map((k) => ({ k, got: true })), ...r.lost.map((k) => ({ k, got: false }))].map(({ k, got }) => (
                              <span
                                key={k}
                                className={cn(
                                  'rounded-full px-2 py-px font-mono text-[12.5px] [overflow-wrap:anywhere]',
                                  got ? 'bg-success-bg text-success' : 'bg-destructive-bg text-destructive',
                                )}
                              >
                                <span className="sr-only">{got ? 'got ' : 'lost '}</span>
                                <span aria-hidden="true">{got ? '+' : '−'}</span>
                                {k}
                              </span>
                            ))}
                          </span>
                        ))}
                      </div>
                    </TableCell>
                    <TableCell data-suffix={n === 1 ? 'person' : 'people'} className="text-right tabular-nums">
                      {n.toLocaleString('en-GB')}
                    </TableCell>
                    <TableCell data-actions className="text-right whitespace-nowrap">
                      {c.undone ? (
                        <Badge>Undone</Badge>
                      ) : c.release && (codes || c.roles.length === 0) ? (
                        <Link to={paths.deploy(slug, c.release.deployment)} className="text-[13px] text-muted-foreground no-underline hover:text-ink">
                          Open deploy
                        </Link>
                      ) : codes ? (
                        <span className="text-[13px] text-faint">Code decides now</span>
                      ) : c.undo_of && c.permission ? null : (
                        <Button variant="secondary" size="sm" aria-label={`Undo the change from ${changedAt(c.at)}`} onClick={() => setUndoing(c)}>
                          <Undo2Icon className="size-3.5" aria-hidden="true" />
                          Undo
                        </Button>
                      )}
                    </TableCell>
                  </TableRow>
                )
              })}
            </TableBody>
          </Table>
        )}
        {pages > 1 || all.length >= LATEST ? (
          <div className="flex flex-wrap items-center justify-between gap-3 border-t border-divider px-4 py-2.5">
            <span className="text-[13px] text-muted-foreground">
              {all.length >= LATEST ? `The latest ${LATEST} changes` : plural(found.length, 'change')}, newest first
            </span>
            <span className="flex gap-2">
              <Button size="sm" variant="secondary" disabled={at === 0} onClick={() => setPage(at - 1)}>
                Previous
              </Button>
              <Button size="sm" variant="secondary" disabled={at >= pages - 1} onClick={() => setPage(at + 1)}>
                Next
              </Button>
            </span>
          </div>
        ) : null}
      </Card>
      {undoing ? <UndoDialog slug={slug} change={undoing} roles={roles} onClose={() => setUndoing(null)} /> : null}
    </>
  )
}
