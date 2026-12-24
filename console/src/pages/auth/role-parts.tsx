import { CheckIcon, MinusIcon, PencilIcon, PlusIcon, RouteIcon, Trash2Icon, UserPlusIcon, Building2Icon } from 'lucide-react'
import type * as React from 'react'
import { useState } from 'react'
import { useNavigate } from 'react-router'

import { PageHeader } from '@/components/layout/PageHeader'
import { SectionTabs } from '@/components/layout/SectionTabs'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuSeparator, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import { Field, Input } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import { toast } from '@/components/ui/toast'
import {
  type AuthPermission,
  type AuthRole,
  type AuthRoleChange,
  type AuthRoleDiff,
  type AuthRoles,
  type AuthSettings,
  errorMessage,
  type Project,
} from '@/lib/api'
import { paths } from '@/lib/paths'
import {
  useAuthRoles,
  useAuthSettings,
  useCreateAuthRole,
  useDeleteAuthRole,
  useProjectRoles,
  usePutAuthSettings,
  useSaveAuthRolePermissions,
  useUndoAuthRoleChange,
  useUpdateAuthRole,
} from '@/lib/queries'
import { useScopedProject } from '@/lib/scope'
import { useUnsavedChanges } from '@/lib/unsaved'
import { cn, plural } from '@/lib/utils'

import { changedAt, diffOf, isSystem, keyOf, listed, nounOf, people, permissionTitle, reached, releaseName, sourceOf } from './orgs-words'

export const MAX_ROLES = 20

/** What every Roles and permissions page needs: the project, its Auth settings, and its organization roles. */
export function useRolesPage() {
  const { project, loading } = useScopedProject()
  const slug = project?.slug ?? ''
  const settings = useAuthSettings(slug)
  const roles = useAuthRoles(slug)
  return { project, loading, slug, settings, roles }
}

/** A small icon in a square, before a note. */
export function IconChip({ children }: { children: React.ReactNode }) {
  return (
    <span aria-hidden="true" className="grid size-8 shrink-0 place-items-center rounded-lg bg-active text-muted-foreground [&_svg]:size-4">
      {children}
    </span>
  )
}

/** The code in a rail. */
export function RailCode({ children }: { children: string }) {
  return (
    <pre className="m-0 overflow-auto rounded-lg border border-divider bg-[color-mix(in_oklab,var(--ink)_3%,var(--card))] px-3.5 py-3 font-mono text-[12px] leading-relaxed text-ink">
      {children}
    </pre>
  )
}

/** A short numbered list in a rail. */
export function Steps({ items }: { items: React.ReactNode[] }) {
  return (
    <ol className="m-0 flex list-none flex-col gap-3 p-0 text-muted-foreground">
      {items.map((x, i) => (
        <li key={i} className="flex gap-3">
          <span aria-hidden="true" className="grid size-5 shrink-0 place-items-center rounded-full bg-active text-[11.5px] tabular-nums">
            {i + 1}
          </span>
          <span className="min-w-0">{x}</span>
        </li>
      ))}
    </ol>
  )
}

/** Whether a role has a permission its code decides: read, not ticked. */
export function HasIt({ on, label }: { on: boolean; label: string }) {
  const Icon = on ? CheckIcon : MinusIcon
  return <Icon role="img" aria-label={label} className={cn('inline-block size-4 shrink-0 align-middle', on ? 'text-success' : 'text-faint')} />
}

/** The header and tabs over the Roles and permissions pages, for a project with organizations. */
export function RolesHeader({
  project,
  settings,
  roles,
  primary = false,
}: {
  project: Project
  settings: AuthSettings
  roles: AuthRoles
  primary?: boolean
}) {
  const slug = project.slug
  const noun = nounOf(settings.orgs)
  const appRoles = useProjectRoles(slug)
  const [making, setMaking] = useState(false)
  const full = roles.roles.length >= MAX_ROLES
  return (
    <>
      <PageHeader
        title="Roles and permissions"
        description={
          sourceOf(roles).decides
            ? `The roles people hold in ${noun.a}. Your code says what each may do.`
            : `What each role may do in ${noun.a}. Floor puts the role in every token, and your backend checks it.`
        }
        actions={
          <Button
            variant={primary ? 'primary' : 'secondary'}
            onClick={() => setMaking(true)}
            disabled={full}
            title={full ? `A project can have ${MAX_ROLES} roles; remove one to make another` : undefined}
          >
            <PlusIcon className="size-4" aria-hidden="true" />
            New role
          </Button>
        }
      />
      <SectionTabs
        label="Roles and permissions"
        tabs={[
          { to: paths.authRoles(slug), label: `${noun.One} roles`, end: true, count: roles.roles.length },
          { to: paths.authAppRoles(slug), label: 'App-wide roles', count: appRoles.data?.length },
          { to: paths.authPermissions(slug), label: 'Permissions', count: roles.permissions.length },
          { to: paths.authRoleChanges(slug), label: 'Changes' },
        ]}
      />
      <NewRoleDialog slug={slug} roles={roles} noun={noun.one} open={making} onOpenChange={setMaking} />
    </>
  )
}

/** `start`: the key it's for, when the code names a role nobody made. */
export function NewRoleDialog({
  slug,
  roles,
  noun,
  open,
  onOpenChange,
  start = '',
}: {
  slug: string
  roles: AuthRoles
  noun: string
  open: boolean
  onOpenChange: (o: boolean) => void
  start?: string
}) {
  const create = useCreateAuthRole(slug)
  const navigate = useNavigate()
  const { decides, file } = sourceOf(roles)
  const [name, setName] = useState(() => start.replace(/[-_]+/g, ' ').replace(/^./, (c) => c.toUpperCase()))
  const [key, setKey] = useState<string | null>(start || null)
  const [description, setDescription] = useState('')
  const [from, setFrom] = useState('')
  const k = key ?? keyOf(name)
  const close = () => {
    onOpenChange(false)
    setName('')
    setKey(null)
    setDescription('')
    setFrom('')
    create.reset()
  }
  return (
    <Dialog open={open} onOpenChange={(o) => (o ? onOpenChange(o) : close())}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>New role</DialogTitle>
          <DialogDescription>
            Members hold one role in each {noun}.{' '}
            {decides ? `It gets what your code gives org:${k || 'its key'} in ${file}.` : 'Give it permissions next, or start from another role’s.'}
          </DialogDescription>
        </DialogHeader>
        <form
          id="ar-new"
          className="flex flex-col gap-3"
          onSubmit={async (e) => {
            e.preventDefault()
            const r = await create
              .mutateAsync({
                key: k,
                name: name.trim(),
                description: description.trim(),
                permissions: (roles.roles.find((x) => x.key === from)?.permissions ?? []).filter((p) => !decides || isSystem(p)),
              })
              .catch(() => null)
            if (!r) return
            toast.success(`${r.name} is made`)
            close()
            void navigate(paths.authRole(slug, r.key))
          }}
        >
          <div className="grid gap-3 sm:grid-cols-2">
            <Field label="Name" htmlFor="ar-name">
              <Input
                id="ar-name"
                value={name}
                onChange={(e) => setName(e.target.value)}
                placeholder="Technician"
                autoComplete="off"
                maxLength={60}
                required
              />
            </Field>
            <Field label="Key" htmlFor="ar-key" hint="In tokens as org_role">
              <Input
                id="ar-key"
                className="font-mono"
                value={k}
                onChange={(e) => setKey(e.target.value)}
                placeholder="technician"
                autoComplete="off"
              />
            </Field>
          </div>
          <Field label="What it's for" htmlFor="ar-desc">
            <Input
              id="ar-desc"
              value={description}
              onChange={(e) => setDescription(e.target.value)}
              placeholder="Works on poles: commands, schedules, alerts"
              autoComplete="off"
              maxLength={300}
            />
          </Field>
          <Field label={decides ? 'Start with the Floor permissions of' : 'Start with the permissions of'} htmlFor="ar-from">
            <Select
              id="ar-from"
              value={from}
              onValueChange={setFrom}
              options={[{ value: '', label: 'None' }, ...roles.roles.map((r) => ({ value: r.key, label: r.name }))]}
            />
          </Field>
          <FormError error={create.error} />
        </form>
        <DialogFooter>
          <Button variant="ghost" onClick={close}>
            Cancel
          </Button>
          <Button type="submit" form="ar-new" disabled={create.isPending || !name.trim() || !k}>
            Make role
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

export function FormError({ error }: { error: unknown }) {
  return error ? (
    <p className="m-0 text-[14px] text-destructive" role="alert">
      {errorMessage(error)}
    </p>
  ) : null
}

/** A role's name and what it's for. */
export function EditRoleDialog({ slug, role, onClose }: { slug: string; role: AuthRole; onClose: () => void }) {
  const update = useUpdateAuthRole(slug)
  const [name, setName] = useState(role.name)
  const [description, setDescription] = useState(role.description)
  return (
    <Dialog open onOpenChange={(o) => (o ? null : onClose())}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Edit {role.name}</DialogTitle>
          <DialogDescription>
            Its key, <code className="font-mono">{role.key}</code>, stays: tokens and your backend use it.
          </DialogDescription>
        </DialogHeader>
        <form
          id="ar-edit"
          className="flex flex-col gap-3"
          onSubmit={(e) => {
            e.preventDefault()
            void update.mutateAsync({ key: role.key, body: { name: name.trim(), description: description.trim() } }).then(onClose, () => undefined)
          }}
        >
          <Field label="Name" htmlFor="ar-e-name">
            <Input id="ar-e-name" value={name} maxLength={60} onChange={(e) => setName(e.target.value)} />
          </Field>
          <Field label="What it's for" htmlFor="ar-e-desc">
            <Input id="ar-e-desc" value={description} maxLength={300} onChange={(e) => setDescription(e.target.value)} />
          </Field>
          <FormError error={update.error} />
        </form>
        <DialogFooter>
          <Button variant="ghost" onClick={onClose}>
            Cancel
          </Button>
          <Button type="submit" form="ar-edit" disabled={update.isPending || !name.trim()}>
            Save
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

/** Removes an organization role, once its people have another. */
export function RemoveRoleDialog({
  slug,
  role,
  roles,
  onClose,
  onRemoved,
}: {
  slug: string
  role: AuthRole
  roles: AuthRole[]
  onClose: () => void
  onRemoved?: () => void
}) {
  const del = useDeleteAuthRole(slug)
  const [to, setTo] = useState('')
  const held = role.members > 0
  return (
    <Dialog open onOpenChange={(o) => (o ? null : onClose())}>
      <DialogContent data-agent-confirm={`Remove ${role.name}?`}>
        <DialogHeader>
          <DialogTitle>Remove {role.name}?</DialogTitle>
          <DialogDescription>
            {held
              ? `${people(role.members)} ${role.members === 1 ? 'has' : 'have'} it. Choose the role they get instead; open invitations get it too.`
              : 'Nobody has it. Open invitations get the role you choose, or go if you choose none.'}
          </DialogDescription>
        </DialogHeader>
        <Field label={held ? 'Their new role' : 'Role for open invitations'} htmlFor="ar-r-to" hint="It reaches running apps within about a minute.">
          <Select
            id="ar-r-to"
            value={to}
            onValueChange={setTo}
            placeholder="Choose a role"
            options={[
              ...(held ? [] : [{ value: '', label: 'None' }]),
              ...roles.filter((r) => r.key !== role.key).map((r) => ({ value: r.key, label: r.name })),
            ]}
          />
        </Field>
        <FormError error={del.error} />
        <DialogFooter>
          <Button variant="ghost" onClick={onClose}>
            Cancel
          </Button>
          <Button
            variant="danger"
            disabled={del.isPending || (held && !to)}
            onClick={() =>
              void del.mutateAsync({ key: role.key, moveTo: to || undefined }).then(
                () => {
                  toast.success(`${role.name} is removed`)
                  onClose()
                  onRemoved?.()
                },
                () => undefined,
              )
            }
          >
            {held ? `Move ${people(role.members)} and remove` : 'Remove role'}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

/** Why a role can't be removed yet, or null when it can. */
export function whyKept(role: AuthRole, roles: AuthRoles, noun: ReturnType<typeof nounOf>) {
  if (role.key === roles.creator_role) return `Whoever makes ${noun.a} gets ${role.name}. Give that to another role first.`
  if (role.key === roles.default_role) return `People who join get ${role.name}. Give that to another role first.`
  return null
}

/** What can be done to a role, from its row or its page. */
export function RoleMenu({
  role,
  roles,
  settings,
  slug,
  trigger,
  onEdit,
  onRemove,
}: {
  role: AuthRole
  roles: AuthRoles
  settings: AuthSettings
  slug: string
  trigger: React.ReactElement
  onEdit: () => void
  onRemove: () => void
}) {
  const put = usePutAuthSettings(slug)
  const noun = nounOf(settings.orgs)
  const kept = whyKept(role, roles, noun)
  const give = (to: 'default_role' | 'creator_role', done: string) =>
    void put.mutateAsync({ ...settings, orgs: { ...settings.orgs, [to]: role.key } }).then(
      () => toast.success(done),
      (e: unknown) => toast.error('That didn’t work', errorMessage(e)),
    )
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>{trigger}</DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="w-[270px]">
        <DropdownMenuItem onSelect={onEdit}>
          <PencilIcon aria-hidden="true" />
          Edit name and description
        </DropdownMenuItem>
        {role.key !== roles.default_role ? (
          <DropdownMenuItem onSelect={() => give('default_role', `People who join get ${role.name}`)}>
            <UserPlusIcon aria-hidden="true" />
            Give it to people who join
          </DropdownMenuItem>
        ) : null}
        {role.key !== roles.creator_role ? (
          <DropdownMenuItem onSelect={() => give('creator_role', `Whoever makes ${noun.a} gets ${role.name}`)}>
            <Building2Icon aria-hidden="true" />
            Give it to new {noun.many}
          </DropdownMenuItem>
        ) : null}
        <DropdownMenuSeparator />
        <DropdownMenuItem tone="danger" disabled={!!kept} onSelect={onRemove}>
          <Trash2Icon aria-hidden="true" />
          Remove {role.name}
        </DropdownMenuItem>
        {kept ? <p className="m-0 px-2.5 pb-2 pl-[34px] text-[12.5px] text-muted-foreground">{kept}</p> : null}
      </DropdownMenuContent>
    </DropdownMenu>
  )
}

/** Edits to what roles may do, kept until they're saved together. Leaving the page asks first. */
export function useRoleDraft(slug: string, roles: AuthRole[]) {
  const [draft, setDraft] = useState<Record<string, string[]>>({})
  const save = useSaveAuthRolePermissions(slug)
  const permsOf = (r: AuthRole) => draft[r.key] ?? r.permissions
  const diffs = roles.flatMap((r) => {
    const d = diffOf(r, permsOf(r))
    return d.gained.length + d.lost.length > 0 ? [d] : []
  })
  const changes = diffs.reduce((n, d) => n + d.gained.length + d.lost.length, 0)
  useUnsavedChanges(changes > 0, 'Role changes')
  return {
    diffs,
    changes,
    permsOf,
    toggle: (r: AuthRole, p: string) => {
      const cur = permsOf(r)
      setDraft({ ...draft, [r.key]: cur.includes(p) ? cur.filter((x) => x !== p) : [...cur, p] })
    },
    /** What saving would do to one permission of a role. */
    change: (r: AuthRole, p: string): 'gets' | 'loses' | null => {
      const [before, after] = [r.permissions.includes(p), permsOf(r).includes(p)]
      return before === after ? null : after ? 'gets' : 'loses'
    },
    discard: () => setDraft({}),
    save: async () => {
      const c = await save.mutateAsync(Object.fromEntries(diffs.map((d) => [d.role, draft[d.role]])))
      setDraft({})
      return c
    },
    saving: save.isPending,
  }
}

/** The bar that waits at the bottom of the page while something isn't saved, with its review. */
export function RoleSaveBar({ slug, roles, draft }: { slug: string; roles: AuthRoles; draft: ReturnType<typeof useRoleDraft> }) {
  const [reviewing, setReviewing] = useState(false)
  const undo = useUndoAuthRoleChange(slug)
  const nameOf = (key: string) => roles.roles.find((r) => r.key === key)?.name ?? key
  const { diffs, changes } = draft
  if (changes === 0) return null
  const one = diffs.length === 1 ? diffs[0] : null
  const total = people(reached(diffs))
  const few = one && changes <= 3
  const { decides, last } = sourceOf(roles)
  const save = async () => {
    try {
      const c = await draft.save()
      setReviewing(false)
      if (!c) return
      toast.success(`Saved for ${people(reached(c.roles))}`, 'Running apps have it within a minute.', undefined, {
        label: 'Undo',
        onClick: () =>
          void undo.mutateAsync(c.id).then(
            () =>
              toast.success(
                'Change undone',
                `${listed(c.roles.map((r) => nameOf(r.role)))} ${c.roles.length === 1 ? 'is as it was' : 'are as they were'} before.`,
              ),
            (e: unknown) => toast.error('That didn’t work', errorMessage(e)),
          ),
      })
    } catch (e) {
      toast.error('That didn’t work', errorMessage(e))
    }
  }
  return (
    <>
      <div
        role="region"
        aria-label="Unsaved changes"
        className="sticky bottom-3 z-20 flex items-center gap-3 rounded-xl border border-border bg-popover px-4 py-3 shadow-float"
      >
        <span className="max-sm:hidden">
          <IconChip>
            <PencilIcon />
          </IconChip>
        </span>
        <div className="min-w-0 flex-1">
          <div className="text-[14px] font-medium text-heading">
            {changes === 1 ? '1 change' : `${changes} changes`}
            <span className="max-sm:hidden">{one ? ` to ${nameOf(one.role)}` : ` in ${diffs.length} roles`}</span>
          </div>
          <div className="truncate text-[13px] text-muted-foreground">
            <span className="max-sm:hidden">
              {few
                ? [
                    one.gained.length ? `Gets ${listed(one.gained)}` : '',
                    one.lost.length ? `${one.gained.length ? 'loses' : 'Loses'} ${listed(one.lost)}` : '',
                    decides && changes === 1 ? 'a Floor permission' : '',
                  ]
                    .filter(Boolean)
                    .join(', ')
                : listed(diffs.map((d) => nameOf(d.role)))}
              {' · '}
            </span>
            {total}
          </div>
        </div>
        <Button variant="ghost" onClick={draft.discard}>
          Discard
        </Button>
        <Button onClick={() => setReviewing(true)}>
          Review<span className="-ml-1 max-sm:hidden"> and save</span>
        </Button>
      </div>
      <Dialog open={reviewing} onOpenChange={setReviewing}>
        <DialogContent className="max-w-[580px]">
          <ReviewTitle diffs={diffs} />
          <DiffList diffs={diffs} nameOf={nameOf} permissions={roles.permissions} checks={roles.checks ?? null} />
          <p className="m-0 text-[13px] text-muted-foreground">
            {roles.checks && diffs.some((d) => d.lost.some((p) => !isSystem(p))) ? (
              <>
                Routes come from what {last ? <code className="font-mono">{last.target}</code> : 'your app'} sent with its last deploy
                {last ? (
                  <>
                    , <code className="font-mono">{releaseName(last)}</code>
                  </>
                ) : null}
                .{' '}
              </>
            ) : null}
            You can undo this afterwards in Changes.
          </p>
          <DialogFooter>
            <Button variant="ghost" onClick={() => setReviewing(false)}>
              Back to editing
            </Button>
            <Button onClick={() => void save()} disabled={draft.saving}>
              {draft.saving ? 'Saving…' : `Save for ${total}`}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </>
  )
}

function ReviewTitle({ diffs }: { diffs: AuthRoleDiff[] }) {
  const losing = reached(diffs.filter((d) => d.lost.length > 0))
  return (
    <DialogHeader>
      <DialogTitle>{losing > 0 ? `${people(losing)} ${losing === 1 ? 'loses' : 'lose'} a permission` : 'Save these changes?'}</DialogTitle>
      <DialogDescription>
        {diffs.length === 1 ? 'One role changes.' : `${diffs.length} roles change.`} Running apps see it within about a minute, with no deploy.
      </DialogDescription>
    </DialogHeader>
  )
}

/**
 * What each role gets and loses, and how many people have it. With `checks`, also what asks for a
 * permission it loses; null there means no live app says.
 */
export function DiffList({
  diffs,
  nameOf,
  permissions,
  checks,
  className,
  where,
}: {
  diffs: AuthRoleDiff[]
  nameOf: (key: string) => string
  permissions: AuthPermission[]
  checks?: Record<string, string[]> | null
  className?: string
  /** `in 4 organizations`, after how many people. */
  where?: (d: AuthRoleDiff) => string
}) {
  return (
    <div className={cn('flex flex-col gap-3', className ?? 'max-h-[45dvh] overflow-auto')}>
      {diffs.map((d) => (
        <section key={d.role} className="shrink-0 overflow-hidden rounded-xl border border-divider" aria-label={nameOf(d.role)}>
          <header className="border-b border-divider bg-active px-4 py-2.5 text-[14px]">
            <b className="font-medium text-heading">{nameOf(d.role)}</b>{' '}
            <span className="ml-1 text-[13px] text-muted-foreground">
              {people(d.people)}
              {where ? ` ${where(d)}` : ''}
            </span>
          </header>
          <ul className="m-0 flex list-none flex-col px-4 py-1.5">
            {[...d.gained.map((key) => ({ key, gets: true })), ...d.lost.map((key) => ({ key, gets: false }))].map(({ key, gets }) => {
              const p = permissions.find((x) => x.key === key)
              const title = p ? permissionTitle(p) : null
              return (
                <li key={key} className="flex flex-wrap items-center gap-x-2.5 py-1.5 text-[14px]">
                  <span className={cn('flex w-[72px] shrink-0 items-center gap-2', gets ? 'text-success' : 'text-destructive')}>
                    {gets ? <PlusIcon className="size-3.5" aria-hidden="true" /> : <MinusIcon className="size-3.5" aria-hidden="true" />}
                    {gets ? 'Gets' : 'Loses'}
                  </span>
                  {title ? <span className="text-heading">{title}</span> : null}
                  <code className={cn('font-mono text-[12.5px] [overflow-wrap:anywhere]', title ? 'ml-auto text-faint' : 'text-heading')}>{key}</code>
                  {!gets && checks !== undefined && !isSystem(key) ? <Checks known={checks !== null} what={checks?.[key] ?? []} /> : null}
                </li>
              )
            })}
          </ul>
        </section>
      ))}
    </div>
  )
}

/** The most routes a lost permission lists. */
const MAX_CHECKS = 6

/** What in the live app asks for a permission somebody is about to lose. */
function Checks({ known, what }: { known: boolean; what: string[] }) {
  const channels = what.filter((w) => w.startsWith('channel '))
  const routes = what.filter((w) => !w.startsWith('channel '))
  const count = [routes.length ? plural(routes.length, 'route') : '', channels.length ? plural(channels.length, 'channel') : '']
    .filter(Boolean)
    .join(' and ')
  return (
    <div className="mt-1 mb-1 w-full rounded-lg border border-divider px-3 py-2 text-[13px] text-muted-foreground">
      <div className="flex items-start gap-2">
        <RouteIcon className="mt-[3px] size-3.5 shrink-0" aria-hidden="true" />
        <span>
          {!known
            ? 'Floor can’t see which routes check it: the app that’s live didn’t say with its deploy.'
            : what.length === 0
              ? 'No route or channel asks for it by name. Your code may still check it inside one.'
              : `${count} ${what.length === 1 ? 'checks' : 'check'} it, so these people are refused there (403).`}
        </span>
      </div>
      {what.length > 0 ? (
        <ul className="m-0 mt-1.5 flex list-none flex-col gap-1 p-0 font-mono text-[12.5px]">
          {what.slice(0, MAX_CHECKS).map((w) => {
            const [kind, ...rest] = w.split(' ')
            return (
              <li key={w} className="flex gap-2.5">
                <span className={cn('w-14 shrink-0 text-faint', kind !== 'channel' && 'text-[11.5px]')}>{kind}</span>
                <span className="min-w-0 [overflow-wrap:anywhere] text-heading">{rest.join(' ')}</span>
              </li>
            )
          })}
          {what.length > MAX_CHECKS ? <li className="font-sans">and {what.length - MAX_CHECKS} more</li> : null}
        </ul>
      ) : null}
    </div>
  )
}

/** Asks once before a change is undone, with what goes back. */
export function UndoDialog({ slug, change, roles, onClose }: { slug: string; change: AuthRoleChange; roles: AuthRoles; onClose: () => void }) {
  const undo = useUndoAuthRoleChange(slug)
  const nameOf = (key: string) => roles.roles.find((r) => r.key === key)?.name ?? key
  // A role deleted since has nothing to go back to.
  const back = change.roles.flatMap((d) => {
    const now = roles.roles.find((r) => r.key === d.role)
    return now ? [{ ...d, gained: d.lost, lost: d.gained, people: now.members }] : []
  })
  const when = changedAt(change.at)
  return (
    <Dialog open onOpenChange={(o) => (o ? null : onClose())}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Undo the change from {when.replace(/^(Today|Yesterday)/, (w) => w.toLowerCase())}?</DialogTitle>
          <DialogDescription>
            {change.permission ? `${change.permission} is made again. ` : ''}
            {people(reached(back))}. Changes made after it stay.
          </DialogDescription>
        </DialogHeader>
        <DiffList diffs={back} nameOf={nameOf} permissions={roles.permissions} />
        <FormError error={undo.error} />
        <DialogFooter>
          <Button variant="ghost" onClick={onClose}>
            Cancel
          </Button>
          <Button
            disabled={undo.isPending}
            onClick={() =>
              void undo.mutateAsync(change.id).then(
                () => {
                  toast.success('Change undone', 'Running apps have it within a minute.')
                  onClose()
                },
                () => undefined,
              )
            }
          >
            {undo.isPending ? 'Undoing…' : 'Undo it'}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
