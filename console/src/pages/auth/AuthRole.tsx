import { EllipsisIcon, MinusIcon, PencilIcon, PlusIcon, Trash2Icon } from 'lucide-react'
import { useState } from 'react'
import { Link, useNavigate, useParams } from 'react-router'

import { DetailState } from '@/components/layout/DetailState'
import { PageHeader } from '@/components/layout/PageHeader'
import { RailSection } from '@/components/layout/Rail'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Checkbox } from '@/components/ui/checkbox'
import { SearchInput } from '@/components/ui/search-input'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import { ApiError, type AuthRole as Role, type AuthRoles, type AuthSettings, type Project } from '@/lib/api'
import { usePaneCrumb } from '@/lib/crumb'
import { paths } from '@/lib/paths'
import { useAuthRoleChanges, useAuthUsers } from '@/lib/queries'
import { cn, formatDate, plural } from '@/lib/utils'

import { WithRoles } from './AuthRoles'
import { PersonChip } from './orgs-shared'
import {
  actorOf,
  CREATOR_KEEPS,
  listed,
  matches,
  nounOf,
  isSystem,
  people,
  permissionGroups,
  permissionTitle,
  releaseName,
  samplePermission,
  sourceOf,
} from './orgs-words'
import { EditRoleDialog, HasIt, RailCode, RemoveRoleDialog, RoleMenu, RoleSaveBar, useRoleDraft, whyKept } from './role-parts'
import { CodeGives, FromCodeTag, SetInCode } from './role-source'

/** Roles and permissions › one organization role: what it may do, by feature. */
export function AuthRole() {
  const { role: key = '' } = useParams()
  return (
    <WithRoles>
      {({ project, settings, roles }) => {
        const role = roles.roles.find((r) => r.key === key)
        if (!role) {
          return (
            <DetailState
              error={new ApiError(404, 'not_found', 'no such role')}
              what="role"
              back={{ to: paths.authRoles(project.slug), label: 'All roles' }}
            />
          )
        }
        return <OneRole key={key} project={project} settings={settings} roles={roles} role={role} />
      }}
    </WithRoles>
  )
}

function OneRole({ project, settings, roles, role }: { project: Project; settings: AuthSettings; roles: AuthRoles; role: Role }) {
  const slug = project.slug
  const noun = nounOf(settings.orgs)
  const navigate = useNavigate()
  const draft = useRoleDraft(slug, roles.roles)
  const [q, setQ] = useState('')
  const [show, setShow] = useState('all')
  const [editing, setEditing] = useState(false)
  const [removing, setRemoving] = useState(false)
  usePaneCrumb(role.name)
  const now = draft.permsOf(role)
  const all = roles.permissions.length
  // What it has, and what it's about to lose: a tick taken off doesn't take its row away.
  const mine = (k: string) => now.includes(k) || role.permissions.includes(k)
  const groups = permissionGroups(roles.permissions)
    .map((g) => ({ ...g, shown: g.permissions.filter((p) => matches(p, q) && (show === 'all' || mine(p.key))) }))
    .filter((g) => g.shown.length > 0)
  const kept = whyKept(role, roles, noun)
  const { decides, file } = sourceOf(roles)
  return (
    <div className="flex flex-col gap-6">
      <PageHeader
        title={role.name}
        description={
          <>
            <code className="mr-2 rounded-full border border-border px-2 py-px font-mono text-[12px] text-muted-foreground">{role.key}</code>
            {role.description ? `${role.description.replace(/\.$/, '')}. ` : ''}
            {role.members > 0
              ? `${people(role.members)} ${role.members === 1 ? 'has' : 'have'} it, in ${plural(role.orgs, noun.one, noun.many)}.`
              : 'Nobody has it yet.'}
          </>
        }
        actions={
          <>
            <Button variant="secondary" onClick={() => setEditing(true)}>
              <PencilIcon className="size-4" aria-hidden="true" />
              Edit name
            </Button>
            <RoleMenu
              role={role}
              roles={roles}
              settings={settings}
              slug={slug}
              onEdit={() => setEditing(true)}
              onRemove={() => setRemoving(true)}
              trigger={
                <Button variant="ghost" size="icon" className="size-9" aria-label={`More for ${role.name}`}>
                  <EllipsisIcon aria-hidden="true" />
                </Button>
              }
            />
          </>
        }
      />
      <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
        <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-5">
          <SetInCode slug={slug} roles={roles} what={role.name} />
          <Card className="gap-0 overflow-hidden p-0">
            <div className="flex flex-wrap items-center gap-2 border-b border-divider px-4 py-3">
              <SearchInput aria-label="Search permissions" placeholder="Search permissions" value={q} onChange={(e) => setQ(e.target.value)} />
              <ToggleGroup type="single" variant="segment" size="sm" aria-label="Show" value={show} onValueChange={(v) => setShow(v || 'all')}>
                <ToggleGroupItem value="all">All {all}</ToggleGroupItem>
                <ToggleGroupItem value="mine">It has {now.length}</ToggleGroupItem>
              </ToggleGroup>
              {decides ? (
                <span className="ml-auto max-sm:hidden">
                  <FromCodeTag />
                </span>
              ) : (
                <span className="ml-auto text-[13.5px] text-muted-foreground tabular-nums max-sm:hidden">
                  {now.length} of {all}
                  {draft.changes > 0 ? ' after this change' : ''}
                </span>
              )}
            </div>
            {groups.length === 0 ? (
              <p className="m-0 px-4 py-4 text-[14px] text-subtle">{q ? 'No permission matches.' : `${role.name} has no permissions yet.`}</p>
            ) : (
              groups.map((g) => (
                <section
                  key={g.feature ?? 'sys:'}
                  aria-label={g.feature ?? 'Floor permissions'}
                  className="border-divider pb-1.5 [&:not(:last-child)]:border-b"
                >
                  <header className="flex flex-wrap items-baseline justify-between gap-x-3 px-4 pt-3.5 pb-1.5 text-[13px] text-muted-foreground">
                    <h2 className={cn('m-0 text-[13px]', g.feature ? 'font-mono font-normal' : 'font-medium')}>{g.feature ?? 'Floor permissions'}</h2>
                    <span className="text-faint tabular-nums">
                      {g.permissions.filter((p) => now.includes(p.key)).length} of {g.permissions.length}
                    </span>
                    {g.feature ? null : (
                      <p className="m-0 basis-full text-[13px]">
                        {decides ? 'Not in your code. Tick them here' : `What Floor itself lets the role do in ${noun.a}, through the auth API`}
                      </p>
                    )}
                  </header>
                  {g.shown.map((p) => {
                    const change = draft.change(role, p.key)
                    const locked = role.key === roles.creator_role && CREATOR_KEEPS.includes(p.key)
                    const title = permissionTitle(p)
                    if (decides && !isSystem(p.key)) {
                      const has = now.includes(p.key)
                      return (
                        <div key={p.key} className="flex items-center gap-3 px-4 py-2">
                          <span className="flex size-[18px] shrink-0 items-center justify-center">
                            <HasIt on={has} label={has ? 'Has it' : 'Doesn’t have it'} />
                          </span>
                          <span className="flex min-w-0 flex-1 flex-col">
                            {title ? <span className={cn('text-[14px]', has ? 'text-heading' : 'text-muted-foreground')}>{title}</span> : null}
                            <span
                              className={cn(
                                'font-mono [overflow-wrap:anywhere]',
                                title ? 'text-[12.5px] text-faint' : has ? 'text-[13.5px] text-heading' : 'text-[13.5px] text-muted-foreground',
                              )}
                            >
                              {p.key}
                            </span>
                          </span>
                        </div>
                      )
                    }
                    return (
                      <label
                        key={p.key}
                        title={locked ? `${role.name} always keeps this, so someone can run each ${noun.one}` : undefined}
                        className={cn(
                          'flex items-center gap-3 px-4 py-2',
                          locked ? 'cursor-not-allowed' : 'cursor-pointer hover:bg-[color-mix(in_oklab,var(--ink)_2.5%,transparent)]',
                          change && 'bg-active',
                        )}
                      >
                        <Checkbox checked={now.includes(p.key)} disabled={locked} onCheckedChange={() => draft.toggle(role, p.key)} />
                        <span className="flex min-w-0 flex-1 flex-col">
                          {title ? <span className="text-[14px] text-heading">{title}</span> : null}
                          <span
                            className={cn('font-mono [overflow-wrap:anywhere]', title ? 'text-[12.5px] text-faint' : 'text-[13.5px] text-heading')}
                          >
                            {p.key}
                          </span>
                        </span>
                        {change ? (
                          <Badge tone={change === 'gets' ? 'success' : 'danger'}>
                            {change === 'gets' ? (
                              <PlusIcon className="size-3" aria-hidden="true" />
                            ) : (
                              <MinusIcon className="size-3" aria-hidden="true" />
                            )}
                            {change === 'gets' ? 'Gets' : 'Loses'}
                          </Badge>
                        ) : null}
                      </label>
                    )
                  })}
                </section>
              ))
            )}
          </Card>
          <RoleSaveBar slug={slug} roles={roles} draft={draft} />
        </div>
        <aside aria-label={`About ${role.name}`} className="rail">
          {decides ? <CodeGives slug={slug} roles={roles} role={role} /> : null}
          <PeopleWithIt slug={slug} role={role} />
          <ChangesToIt slug={slug} role={role} />
          {decides ? null : (
            <RailSection title="In your backend">
              <RailCode>{`cx.require("${samplePermission(now)}")?;`}</RailCode>
              <p className="m-0 mt-2.5 text-[13px] text-muted-foreground">
                After you save, their next request is checked against the new list within about a minute.
              </p>
            </RailSection>
          )}
          <RailSection title="Remove">
            <p className="m-0 mb-2.5 text-[13px] text-muted-foreground">
              {kept ??
                (role.members > 0
                  ? `Its ${people(role.members)} ${role.members === 1 ? 'moves' : 'move'} to a role you choose first.`
                  : 'Nobody has it.')}
              {decides && role.permissions.some((p) => !isSystem(p)) ? ` Take it out of ${file} too.` : ''}
            </p>
            <Button variant="secondary" size="sm" className="w-full" disabled={!!kept} onClick={() => setRemoving(true)}>
              <Trash2Icon className="size-3.5" aria-hidden="true" />
              Remove {role.name}
            </Button>
          </RailSection>
        </aside>
      </div>
      {editing ? <EditRoleDialog slug={slug} role={role} onClose={() => setEditing(false)} /> : null}
      {removing ? (
        <RemoveRoleDialog
          slug={slug}
          role={role}
          roles={roles.roles}
          onClose={() => setRemoving(false)}
          onRemoved={() => void navigate(paths.authRoles(slug), { replace: true })}
        />
      ) : null}
    </div>
  )
}

function PeopleWithIt({ slug, role }: { slug: string; role: Role }) {
  const users = useAuthUsers(slug, { org_role: role.key }, role.members > 0)
  const list = (users.data?.users ?? []).slice(0, 4)
  return (
    <RailSection
      title="People with it"
      link={
        role.members > 0
          ? {
              to: paths.authUsersWith(slug, 'org', role.key),
              label: `${role.members > 1 ? `All ${role.members.toLocaleString('en-GB')}` : 'See them'} in Users`,
            }
          : undefined
      }
    >
      {list.length === 0 ? (
        <p className="m-0 text-muted-foreground">{role.members > 0 ? '\u00a0' : 'Nobody yet.'}</p>
      ) : (
        <ul className="m-0 flex list-none flex-col gap-3 p-0">
          {list.map((u) => {
            const who = u.name || u.email || u.username || u.phone || 'Someone'
            return (
              <li key={u.id} className="flex items-center gap-3">
                <PersonChip name={who} />
                <span className="flex min-w-0 flex-col">
                  <span className="truncate text-heading">{who}</span>
                  <span className="truncate text-[13px] text-muted-foreground">
                    {listed((u.orgs ?? []).filter((o) => o.role === role.key).map((o) => o.name))}
                  </span>
                </span>
              </li>
            )
          })}
        </ul>
      )}
    </RailSection>
  )
}

function ChangesToIt({ slug, role }: { slug: string; role: Role }) {
  const changes = useAuthRoleChanges(slug)
  const list = (changes.data ?? []).filter((c) => c.roles.some((r) => r.role === role.key)).slice(0, 3)
  return (
    <RailSection title="Changes to this role" link={{ to: paths.authRoleChanges(slug), label: 'All changes' }}>
      {list.length === 0 ? (
        <p className="m-0 text-muted-foreground">{changes.isSuccess ? 'None yet.' : '\u00a0'}</p>
      ) : (
        <ol className="m-0 flex list-none flex-col gap-3.5 p-0">
          {list.map((c) => {
            const d = c.roles.find((r) => r.role === role.key)!
            return (
              <li key={c.id} className="flex gap-3">
                <span aria-hidden="true" className={cn('mt-[7px] size-2 shrink-0 rounded-full', c.undone ? 'bg-faint' : 'bg-success')} />
                <div className="min-w-0">
                  <div className="[overflow-wrap:anywhere] text-heading">
                    {[d.gained.length ? `Got ${listed(d.gained)}` : '', d.lost.length ? `${d.gained.length ? 'lost' : 'Lost'} ${listed(d.lost)}` : '']
                      .filter(Boolean)
                      .join(', ')}
                  </div>
                  <div className="text-[13px] [overflow-wrap:anywhere] text-muted-foreground">
                    {c.release ? (
                      <Link to={paths.deploy(slug, c.release.deployment)} className="text-muted-foreground no-underline hover:text-ink">
                        Deploy <span className="font-mono">{releaseName(c.release)}</span>
                      </Link>
                    ) : (
                      actorOf(c.actor).name
                    )}{' '}
                    · {formatDate(c.at)}
                    {c.undone ? ' · undone' : ''}
                  </div>
                </div>
              </li>
            )
          })}
        </ol>
      )}
    </RailSection>
  )
}
