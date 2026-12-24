import { EllipsisIcon, FileCodeIcon, PencilIcon, PlusIcon, Trash2Icon, UserPlusIcon, UsersIcon } from 'lucide-react'
import type * as React from 'react'
import { useState } from 'react'
import { Link, useNavigate } from 'react-router'

import { LoadError } from '@/components/layout/LoadError'
import { PageHeader } from '@/components/layout/PageHeader'
import { RailSection } from '@/components/layout/Rail'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuSeparator, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import { Field, Input } from '@/components/ui/input'
import { SearchInput } from '@/components/ui/search-input'
import { Select } from '@/components/ui/select'
import { SkeletonRows } from '@/components/ui/skeleton'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { toast } from '@/components/ui/toast'
import type { AuthSettings, Project, RoleInUse } from '@/lib/api'
import { paths } from '@/lib/paths'
import { useAuthUsers, useProjectRoles, usePutAuthSettings, useSetRoleDefs } from '@/lib/queries'
import { cn, plural } from '@/lib/utils'

import { PersonChip } from './orgs-shared'
import { people } from './orgs-words'
import { FormError, IconChip, RailCode } from './role-parts'

const roleOk = (r: string) => /^[a-z][a-z0-9_-]{0,31}$/.test(r)
const defs = (roles: RoleInUse[]) => roles.map(({ role, description }) => ({ role, description }))

/** The project's own roles: a person holds one, in the whole app. With `about`, the toolbar says it instead of searching. */
export function ProjectRolesCard({
  project,
  settings,
  about,
  adding: asked,
  onAdding,
}: {
  project: Project
  settings: AuthSettings
  about?: string
  /** Whether the new role's form is open, when the page's own button opens it. */
  adding?: boolean
  onAdding?: (on: boolean) => void
}) {
  const slug = project.slug
  const saved = useProjectRoles(slug)
  const navigate = useNavigate()
  const [q, setQ] = useState('')
  const [open, setOpen] = useState(false)
  const adding = asked ?? open
  const setAdding = onAdding ?? setOpen
  const [editing, setEditing] = useState<RoleInUse | null>(null)
  const [removing, setRemoving] = useState<RoleInUse | null>(null)
  const roles = saved.data ?? []
  const w = q.trim().toLowerCase()
  const shown = roles.filter((r) => !w || r.role.includes(w) || r.description.toLowerCase().includes(w))
  return (
    <>
      <Card className="gap-0 overflow-hidden p-0">
        <div className="flex flex-wrap items-center gap-2 border-b border-divider px-4 py-3">
          {about ? (
            <span className="min-w-0 flex-[1_1_220px] text-[13.5px] text-muted-foreground">{about}</span>
          ) : (
            <SearchInput aria-label="Search roles" placeholder="Search roles" value={q} onChange={(e) => setQ(e.target.value)} />
          )}
          {about ? (
            <Button variant="secondary" size="sm" onClick={() => setAdding(true)} disabled={!saved.data || adding}>
              <PlusIcon className="size-3.5" aria-hidden="true" />
              Add role
            </Button>
          ) : saved.data ? (
            <span className="ml-auto text-[13.5px] text-muted-foreground tabular-nums">
              {plural(roles.length, 'role')} · {people(roles.reduce((n, r) => n + r.users, 0))}
            </span>
          ) : null}
        </div>
        {adding && saved.data ? <AddRole slug={slug} roles={roles} onClose={() => setAdding(false)} /> : null}
        {saved.isLoadingError ? (
          <LoadError error={saved.error} what="the roles" />
        ) : !saved.data ? (
          <SkeletonRows rows={4} />
        ) : roles.length === 0 ? (
          adding ? null : (
            <NoneYet title="No roles yet" onAdd={() => setAdding(true)} />
          )
        ) : shown.length === 0 ? (
          <p className="m-0 px-4 py-4 text-[14px] text-subtle">No role matches.</p>
        ) : (
          <Table stack="lines" stackBelow={560} className="text-[14px]">
            <TableHeader>
              <TableRow>
                <TableHead>Role</TableHead>
                <TableHead>What it&apos;s for</TableHead>
                <TableHead>
                  <span className="sr-only">Who gets it</span>
                </TableHead>
                <TableHead className="text-right">People</TableHead>
                <TableHead>
                  <span className="sr-only">Actions</span>
                </TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {shown.map((r) => {
                const signup = settings.signup_role === r.role
                return (
                  <TableRow key={r.role}>
                    <TableCell className="py-3.5 font-mono text-[13.5px] whitespace-nowrap text-heading">{r.role}</TableCell>
                    <TableCell data-line className="text-muted-foreground">
                      {r.description}
                    </TableCell>
                    <TableCell className="whitespace-nowrap">{signup ? <Badge>New sign-ups</Badge> : null}</TableCell>
                    <TableCell data-suffix={r.users === 1 ? 'person' : 'people'} className="text-right tabular-nums">
                      {r.users.toLocaleString('en-GB')}
                    </TableCell>
                    <TableCell data-actions className="w-14 py-1.5 text-right">
                      <DropdownMenu>
                        <DropdownMenuTrigger asChild>
                          <Button variant="ghost" size="icon" aria-label={`Actions for ${r.role}`}>
                            <EllipsisIcon aria-hidden="true" />
                          </Button>
                        </DropdownMenuTrigger>
                        <DropdownMenuContent align="end" className="w-[260px]">
                          <DropdownMenuItem onSelect={() => setEditing(r)}>
                            <PencilIcon aria-hidden="true" />
                            Edit what it&apos;s for
                          </DropdownMenuItem>
                          <DropdownMenuItem onSelect={() => void navigate(paths.authUsersWith(slug, 'app', r.role))}>
                            <UsersIcon aria-hidden="true" />
                            See who has it
                          </DropdownMenuItem>
                          {signup ? (
                            <DropdownMenuItem onSelect={() => void navigate(paths.authSignups(slug))}>
                              <UserPlusIcon aria-hidden="true" />
                              Open Sign-ups
                            </DropdownMenuItem>
                          ) : null}
                          <DropdownMenuSeparator />
                          <DropdownMenuItem tone="danger" disabled={signup} onSelect={() => setRemoving(r)}>
                            <Trash2Icon aria-hidden="true" />
                            Remove {r.role}
                          </DropdownMenuItem>
                          {signup ? (
                            <p className="m-0 px-2.5 pb-2 pl-[34px] text-[12.5px] text-muted-foreground">New sign-ups get it. Choose another role in Sign-ups first.</p>
                          ) : null}
                        </DropdownMenuContent>
                      </DropdownMenu>
                    </TableCell>
                  </TableRow>
                )
              })}
            </TableBody>
          </Table>
        )}
        {roles.length === 1 && !about && !adding ? (
          <div className="border-t border-divider">
            <NoneYet
              title={
                <>
                  Everyone has <code className="font-mono">{roles[0].role}</code> so far
                </>
              }
              onAdd={() => setAdding(true)}
            />
          </div>
        ) : null}
      </Card>
      {editing ? <EditRole slug={slug} role={editing} roles={roles} onClose={() => setEditing(null)} /> : null}
      {removing ? <RemoveRole slug={slug} role={removing} roles={roles} onClose={() => setRemoving(null)} /> : null}
    </>
  )
}

function NoneYet({ title, onAdd }: { title: React.ReactNode; onAdd: () => void }) {
  return (
    <div className="flex flex-col items-center gap-2 px-4 py-8 text-center">
      <h2 className="m-0 text-[15px] font-medium text-heading">{title}</h2>
      <p className="m-0 max-w-[380px] text-muted-foreground">
        Add a role like <code className="font-mono text-[13px]">admin</code> or <code className="font-mono text-[13px]">guard</code>, then say in permissions.rs what it may do.
      </p>
      <Button className="mt-2" onClick={onAdd}>
        <PlusIcon className="size-4" aria-hidden="true" />
        Add role
      </Button>
    </div>
  )
}

function AddRole({ slug, roles, onClose }: { slug: string; roles: RoleInUse[]; onClose: () => void }) {
  const set = useSetRoleDefs(slug)
  const [name, setName] = useState('')
  const [description, setDescription] = useState('')
  const [error, setError] = useState<string | null>(null)
  function add(e: React.FormEvent) {
    e.preventDefault()
    const role = name.trim().toLowerCase()
    if (!roleOk(role)) return setError("Lowercase letters, digits, '_' and '-', starting with a letter.")
    if (roles.some((r) => r.role === role)) return setError('That role is here already.')
    setError(null)
    void set.mutateAsync({ roles: [...defs(roles), { role, description: description.trim() }] }).then(
      () => {
        toast.success(`${role} is added`)
        onClose()
      },
      () => undefined,
    )
  }
  return (
    <form onSubmit={add} className="flex flex-col gap-3 border-b border-divider bg-inner px-4 py-4">
      <div className="grid gap-3 sm:grid-cols-[minmax(0,1fr)_minmax(0,2fr)]">
        <Field label="Role, as your code names it" htmlFor="pr-name">
          <Input id="pr-name" autoFocus className="font-mono" value={name} onChange={(e) => setName(e.target.value)} placeholder="visitor_desk" autoComplete="off" maxLength={32} required />
        </Field>
        <Field label="What it's for" htmlFor="pr-desc">
          <Input id="pr-desc" value={description} onChange={(e) => setDescription(e.target.value)} placeholder="Books visits at reception" autoComplete="off" />
        </Field>
      </div>
      <div className="flex flex-wrap items-center justify-end gap-2">
        {error ? (
          <p className="m-0 mr-auto text-[13.5px] text-destructive" role="alert">
            {error}
          </p>
        ) : set.error ? (
          <span className="mr-auto">
            <FormError error={set.error} />
          </span>
        ) : (
          <span className="mr-auto text-[13px] text-muted-foreground">Lower case, digits, _ and -. It goes in tokens as it is.</span>
        )}
        <Button variant="ghost" size="sm" onClick={onClose}>
          Cancel
        </Button>
        <Button type="submit" size="sm" disabled={set.isPending || !name.trim()}>
          Add role
        </Button>
      </div>
    </form>
  )
}

function EditRole({ slug, role, roles, onClose }: { slug: string; role: RoleInUse; roles: RoleInUse[]; onClose: () => void }) {
  const set = useSetRoleDefs(slug)
  const [description, setDescription] = useState(role.description)
  return (
    <Dialog open onOpenChange={(o) => (o ? null : onClose())}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>
            Edit <span className="font-mono">{role.role}</span>
          </DialogTitle>
          <DialogDescription>Its name stays: tokens and your code use it.</DialogDescription>
        </DialogHeader>
        <form
          id="pr-edit"
          onSubmit={(e) => {
            e.preventDefault()
            void set
              .mutateAsync({ roles: defs(roles).map((r) => (r.role === role.role ? { ...r, description: description.trim() } : r)) })
              .then(onClose, () => undefined)
          }}
        >
          <Field label="What it's for" htmlFor="pr-e-desc">
            <Input id="pr-e-desc" value={description} onChange={(e) => setDescription(e.target.value)} />
          </Field>
        </form>
        <FormError error={set.error} />
        <DialogFooter>
          <Button variant="ghost" onClick={onClose}>
            Cancel
          </Button>
          <Button type="submit" form="pr-edit" disabled={set.isPending}>
            Save
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

/** Removes a role, once the people who have it are given another. */
function RemoveRole({ slug, role, roles, onClose }: { slug: string; role: RoleInUse; roles: RoleInUse[]; onClose: () => void }) {
  const set = useSetRoleDefs(slug)
  const held = role.users > 0
  const users = useAuthUsers(slug, { role: role.role }, held)
  const [to, setTo] = useState('')
  const some = (users.data?.users ?? []).slice(0, 4)
  const more = role.users - some.length
  const others = roles.filter((r) => r.role !== role.role)
  return (
    <Dialog open onOpenChange={(o) => (o ? null : onClose())}>
      <DialogContent className="max-w-[540px]" data-agent-confirm={`Remove ${role.role}?`}>
        <DialogHeader>
          <DialogTitle>
            Remove <span className="font-mono">{role.role}</span>?
          </DialogTitle>
          <DialogDescription>
            {!held
              ? 'Nobody has it.'
              : others.length === 0
                ? `${people(role.users)} ${role.users === 1 ? 'has' : 'have'} it, and there's no other role to give them. Add one first.`
                : `${people(role.users)} ${role.users === 1 ? 'has' : 'have'} it. Choose the role they get instead.`}
          </DialogDescription>
        </DialogHeader>
        {some.length > 0 ? (
          <ul className="m-0 flex list-none flex-col gap-3 rounded-xl border border-divider px-4 py-3.5">
            {some.map((u) => {
              const who = u.name || u.email || u.username || u.phone || 'Someone'
              const contact = u.email || u.phone || u.username || ''
              return (
                <li key={u.id} className="flex items-center gap-3">
                  <PersonChip name={who} />
                  <span className="flex min-w-0 flex-col">
                    <span className="truncate text-heading">{who}</span>
                    {contact !== who ? <span className="truncate text-[13px] text-muted-foreground">{contact}</span> : null}
                  </span>
                </li>
              )
            })}
            {more > 0 ? <li className="text-[13px] text-muted-foreground">and {people(more)} more</li> : null}
          </ul>
        ) : null}
        {held && others.length > 0 ? (
          <Field label="Their new role" htmlFor="pr-r-to" hint="Each of them gets it with their next token.">
            <Select
              id="pr-r-to"
              value={to}
              onValueChange={setTo}
              placeholder="Choose a role"
              options={others.map((r) => ({ value: r.role, label: r.description ? `${r.role} · ${r.description}` : r.role }))}
            />
          </Field>
        ) : null}
        <div className="flex items-start gap-3 rounded-xl border border-divider bg-inner px-4 py-3.5 text-[13.5px] text-muted-foreground">
          <IconChip>
            <FileCodeIcon />
          </IconChip>
          <span>
            If <code className="font-mono text-[13px]">permissions.rs</code> names <code className="font-mono text-[13px]">{role.role}</code>, nobody will match it any more. Take it out in your next deploy.
          </span>
        </div>
        <FormError error={set.error} />
        <DialogFooter>
          <Button variant="ghost" onClick={onClose}>
            Cancel
          </Button>
          <Button
            variant="danger"
            disabled={set.isPending || (held && !to)}
            onClick={() =>
              void set.mutateAsync({ roles: defs(others), replace: held ? { [role.role]: to } : undefined }).then(
                () => {
                  toast.success(`${role.role} is removed`, held ? `${people(role.users)} moved to ${to}.` : undefined)
                  onClose()
                },
                () => undefined,
              )
            }
          >
            {held ? `Move ${people(role.users)} and remove` : 'Remove role'}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

const WHO = [
  { many: false, title: 'One organization', body: 'A site, a school or a company. Each person has one role in the app.' },
  { many: true, title: 'Many customers', body: 'Each customer is an organization with its own members, and people have a role in each.' },
]

/** Who uses the app: one organization, or many customers. It turns Auth's organizations on. */
function WhoDialog({ project, settings, onClose }: { project: Project; settings: AuthSettings; onClose: () => void }) {
  const put = usePutAuthSettings(project.slug)
  const [many, setMany] = useState(settings.orgs.on)
  return (
    <Dialog open onOpenChange={(o) => (o ? null : onClose())}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle id="pr-who">Who uses {project.name}?</DialogTitle>
          <DialogDescription>Nobody loses their role when you change it. You can change it back in the organization settings.</DialogDescription>
        </DialogHeader>
        <div role="radiogroup" aria-labelledby="pr-who" className="flex flex-col gap-2.5">
          {WHO.map((w) => {
            const on = many === w.many
            return (
              <label
                key={w.title}
                className={cn(
                  'flex cursor-pointer items-start gap-3 rounded-xl border px-4 py-3.5 has-focus-visible:outline-2 has-focus-visible:outline-offset-2 has-focus-visible:outline-ring',
                  on ? 'border-[color-mix(in_oklab,var(--primary)_55%,var(--border))] bg-accent' : 'border-border hover:bg-active',
                )}
              >
                <input type="radio" name="pr-who" className="sr-only" checked={on} onChange={() => setMany(w.many)} />
                <span
                  aria-hidden="true"
                  className={cn('mt-0.5 flex size-[18px] shrink-0 items-center justify-center rounded-full border', on ? 'border-primary' : 'border-input')}
                >
                  {on ? <span className="size-2 rounded-full bg-primary" /> : null}
                </span>
                <span className="flex flex-col gap-0.5">
                  <span className="text-[14.5px] font-medium text-heading">{w.title}</span>
                  <span className="text-[13.5px] text-muted-foreground">{w.body}</span>
                </span>
              </label>
            )
          })}
        </div>
        <FormError error={put.error} />
        <DialogFooter>
          <Button variant="ghost" onClick={onClose}>
            Cancel
          </Button>
          <Button
            disabled={put.isPending || many === settings.orgs.on}
            onClick={() =>
              void put.mutateAsync({ ...settings, orgs: { ...settings.orgs, on: many } }).then(
                () => {
                  toast.success(many ? 'Organizations are on' : 'Organizations are off')
                  onClose()
                },
                () => undefined,
              )
            }
          >
            Save
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

/** In a rail: where the code says what the project's own roles may do. */
export function RoleCodeSection({ slug }: { slug: string }) {
  const roles = useProjectRoles(slug)
  const [first = 'admin', second = 'guard'] = (roles.data ?? []).map((r) => (r.role.includes('-') ? `"${r.role}"` : r.role))
  return (
    <RailSection title="What each role may do">
      <RailCode>{`// permissions.rs
floor::permissions! {
  gates: {
    open: [${first}, ${second}],
  },
  vehicles: {
    edit: [${first}, ${second}(own)],
  },
}`}</RailCode>
      <p className="m-0 mt-2.5 text-[13px] text-muted-foreground">
        Set in your code and shipped with each deploy, so a change is tested like any other. This page doesn&apos;t change it.{' '}
        <a href="https://usefloor.dev/docs/build/realtime-and-permissions" target="_blank" rel="noreferrer">
          Read more
        </a>
      </p>
    </RailSection>
  )
}

export function SignupRoleSection({ slug, settings }: { slug: string; settings: AuthSettings }) {
  return (
    <RailSection title="New sign-ups get" link={{ to: paths.authSignups(slug), label: 'Change in Sign-ups' }}>
      <p className="m-0 text-heading">{settings.signup_role ? <code className="font-mono text-[13.5px]">{settings.signup_role}</code> : 'No role'}</p>
    </RailSection>
  )
}

/** Auth › Roles and permissions for an app one organization uses: a role per person, and what each may do in the code. */
export function SingleOrgRoles({ project, settings }: { project: Project; settings: AuthSettings }) {
  const slug = project.slug
  const [adding, setAdding] = useState(false)
  const [who, setWho] = useState(false)
  return (
    <div className="flex flex-col gap-6">
      <PageHeader
        title="Roles and permissions"
        description={`Each person who signs in to ${project.name} has one role. Your code says what each role may do.`}
        actions={
          <Button onClick={() => setAdding(true)} disabled={adding}>
            <PlusIcon className="size-4" aria-hidden="true" />
            Add role
          </Button>
        }
      />
      <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
        <div className="min-w-0 flex-[999_1_560px]">
          <ProjectRolesCard project={project} settings={settings} adding={adding} onAdding={setAdding} />
        </div>
        <aside aria-label="About roles" className="rail">
          <RoleCodeSection slug={slug} />
          <SignupRoleSection slug={slug} settings={settings} />
          <RailSection title={`Who uses ${project.name}`}>
            <p className="m-0 mb-2.5 text-[13px] text-muted-foreground">One organization. Each person has one role in the app.</p>
            <Button variant="secondary" size="sm" className="w-full" onClick={() => setWho(true)}>
              Change
            </Button>
          </RailSection>
          <RailSection title="Who has which role" link={{ to: paths.authUsers(slug), label: 'Users' }}>
            <p className="m-0 text-[13px] text-muted-foreground">
              Give someone a role, or change it, in <Link to={paths.authUsers(slug)}>Users</Link>.
            </p>
          </RailSection>
        </aside>
      </div>
      {who ? <WhoDialog project={project} settings={settings} onClose={() => setWho(false)} /> : null}
    </div>
  )
}
