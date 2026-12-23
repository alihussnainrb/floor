import { BookOpenIcon, ChevronDownIcon, ClockIcon, EllipsisIcon, PlusIcon } from 'lucide-react'
import type * as React from 'react'
import { useState } from 'react'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { LoadErrorPage } from '@/components/layout/LoadError'
import { PageHeader } from '@/components/layout/PageHeader'
import { RailRow } from '@/components/layout/Rail'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { Card } from '@/components/ui/card'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import { Field, Input } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import { toast } from '@/components/ui/toast'
import { PageSkeleton } from '@/components/ui/skeleton'
import { type AuthRole, type AuthRoles as Roles, errorMessage } from '@/lib/api'
import {
  useAuthRoles,
  useAuthSettings,
  useCreateAuthPermission,
  useCreateAuthRole,
  useDeleteAuthPermission,
  useDeleteAuthRole,
  usePutAuthSettings,
  useUpdateAuthRole,
} from '@/lib/queries'
import { useScopedProject } from '@/lib/scope'

import { ProjectRolesCard, SingleOrgRoles } from './ProjectRoles'
import { ReviewRoles, RoleChangesCard } from './RoleChanges'
import { diffOf, nounOf, splitPermission, SYSTEM_PERMISSIONS } from './orgs-words'

const MAX_ROLES = 20

/** `Billing admin` → `billing-admin`. */
function keyOf(name: string) {
  return name
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^[^a-z]+/, '')
    .replace(/-+$/, '')
    .slice(0, 32)
}

function NewRoleDialog({ slug, roles, open, onOpenChange, onMade }: { slug: string; roles: Roles; open: boolean; onOpenChange: (o: boolean) => void; onMade: (key: string) => void }) {
  const create = useCreateAuthRole(slug)
  const [name, setName] = useState('')
  const [key, setKey] = useState<string | null>(null)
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
          <DialogDescription>Members hold one role in each organization. Give it permissions after, or start from another role&apos;s.</DialogDescription>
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
                permissions: roles.roles.find((x) => x.key === from)?.permissions ?? [],
              })
              .catch(() => null)
            if (!r) return
            toast.success(`${r.name} is made`)
            onMade(r.key)
            close()
          }}
        >
          <div className="grid gap-3 sm:grid-cols-2">
            <Field label="Name" htmlFor="ar-name">
              <Input id="ar-name" value={name} onChange={(e) => setName(e.target.value)} placeholder="Technician" autoComplete="off" required />
            </Field>
            <Field label="Key" htmlFor="ar-key" hint="In tokens as org_role">
              <Input id="ar-key" className="font-mono" value={k} onChange={(e) => setKey(e.target.value)} placeholder="technician" autoComplete="off" />
            </Field>
          </div>
          <Field label="What it's for" htmlFor="ar-desc">
            <Input id="ar-desc" value={description} onChange={(e) => setDescription(e.target.value)} placeholder="Works on poles: commands, schedules, alerts" autoComplete="off" />
          </Field>
          <div className="flex flex-col gap-1.5">
            <label htmlFor="ar-from" className="font-medium text-heading">
              Start with the permissions of
            </label>
            <Select
              id="ar-from"
              value={from}
              onValueChange={setFrom}
              options={[{ value: '', label: 'None' }, ...roles.roles.map((r) => ({ value: r.key, label: r.name }))]}
            />
          </div>
          {create.error ? (
            <p className="m-0 text-[14px] text-destructive" role="alert">
              {errorMessage(create.error)}
            </p>
          ) : null}
        </form>
        <DialogFooter>
          <Button variant="secondary" onClick={close}>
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

function DetailsDialog({ slug, role, onClose }: { slug: string; role: AuthRole; onClose: () => void }) {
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
        <div className="flex flex-col gap-3">
          <Field label="Name" htmlFor="ar-e-name">
            <Input id="ar-e-name" value={name} onChange={(e) => setName(e.target.value)} />
          </Field>
          <Field label="What it's for" htmlFor="ar-e-desc">
            <Input id="ar-e-desc" value={description} onChange={(e) => setDescription(e.target.value)} />
          </Field>
          {update.error ? <p className="m-0 text-[14px] text-destructive">{errorMessage(update.error)}</p> : null}
        </div>
        <DialogFooter>
          <Button variant="secondary" onClick={onClose}>
            Cancel
          </Button>
          <Button
            disabled={update.isPending || !name.trim()}
            onClick={async () => {
              const ok = await update.mutateAsync({ key: role.key, body: { name: name.trim(), description: description.trim() } }).then(
                () => true,
                () => false,
              )
              if (ok) onClose()
            }}
          >
            Save
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

function NewFeatureDialog({ slug, open, onOpenChange, onMade }: { slug: string; open: boolean; onOpenChange: (o: boolean) => void; onMade: (keys: string[]) => void }) {
  const create = useCreateAuthPermission(slug)
  const [feature, setFeature] = useState('')
  const [actions, setActions] = useState('read, update')
  const [error, setError] = useState<string | null>(null)
  const close = () => {
    onOpenChange(false)
    setFeature('')
    setActions('read, update')
    setError(null)
  }
  const f = keyOf(feature)
  const list = actions
    .split(',')
    .map((a) => keyOf(a))
    .filter(Boolean)
  return (
    <Dialog open={open} onOpenChange={(o) => (o ? onOpenChange(o) : close())}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>New feature</DialogTitle>
          <DialogDescription>A part of your product and what people may do with it. Each becomes a permission, like devices:command.</DialogDescription>
        </DialogHeader>
        <form
          id="ar-feature"
          className="flex flex-col gap-3"
          onSubmit={async (e) => {
            e.preventDefault()
            setError(null)
            const made: string[] = []
            for (const a of list) {
              const p = await create.mutateAsync({ key: `${f}:${a}` }).catch((err: unknown) => {
                setError(errorMessage(err))
                return null
              })
              if (!p) return
              made.push(p.key)
            }
            onMade(made)
            close()
          }}
        >
          <Field label="Feature" htmlFor="ar-f-name" hint={f ? `${f}:*` : 'devices, schedules, reports…'}>
            <Input id="ar-f-name" value={feature} onChange={(e) => setFeature(e.target.value)} placeholder="devices" autoComplete="off" required />
          </Field>
          <Field label="Actions" htmlFor="ar-f-actions" hint="Separated by commas">
            <Input id="ar-f-actions" value={actions} onChange={(e) => setActions(e.target.value)} placeholder="read, command, configure" autoComplete="off" />
          </Field>
          {error ? (
            <p className="m-0 text-[14px] text-destructive" role="alert">
              {error}
            </p>
          ) : null}
        </form>
        <DialogFooter>
          <Button variant="secondary" onClick={close}>
            Cancel
          </Button>
          <Button type="submit" form="ar-feature" disabled={create.isPending || !f || list.length === 0}>
            Add
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

function AddAction({ onAdd }: { onAdd: (action: string) => Promise<void> }) {
  const [open, setOpen] = useState(false)
  const [value, setValue] = useState('')
  if (!open) {
    return (
      <button
        type="button"
        onClick={() => setOpen(true)}
        className="flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-dashed border-border bg-transparent px-2.5 text-[12.5px] text-faint hover:text-ink"
      >
        <PlusIcon className="size-3.5" aria-hidden="true" />
        action
      </button>
    )
  }
  return (
    <form
      className="flex items-center gap-1"
      onSubmit={async (e) => {
        e.preventDefault()
        if (!keyOf(value)) return
        await onAdd(keyOf(value))
        setValue('')
        setOpen(false)
      }}
    >
      <Input
        aria-label="New action"
        autoFocus
        className="h-8 w-[120px] font-mono text-[12.5px]"
        value={value}
        onChange={(e) => setValue(e.target.value)}
        onBlur={() => !value && setOpen(false)}
        placeholder="export"
      />
    </form>
  )
}

/** One role's column header, with its menu. */
function RoleHead({
  role,
  creator,
  dflt,
  onEdit,
  onDefault,
  onDelete,
}: {
  role: AuthRole
  creator: boolean
  dflt: boolean
  onEdit: () => void
  onDefault: () => void
  onDelete: () => void
}) {
  return (
    <th scope="col" className="px-1 py-3 text-center align-bottom font-normal @min-[560px]/pane:px-3">
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <button
            type="button"
            className="mx-auto flex cursor-pointer flex-col items-center gap-0.5 rounded-lg border-0 bg-transparent px-2 py-1 hover:bg-active"
            aria-label={`${role.name} role`}
            title={`${role.key} in tokens`}
          >
            <span className="flex items-center gap-1.5 text-[14px] font-medium text-heading">
              {role.name}
              <ChevronDownIcon className="size-3.5 text-faint" aria-hidden="true" />
            </span>
            <span className="font-mono text-[12px] text-faint tabular-nums">
              {role.members.toLocaleString('en-GB')} <span className="max-md:sr-only">{role.members === 1 ? 'person' : 'people'}</span>
            </span>
          </button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="center">
          <DropdownMenuItem onSelect={onEdit}>Edit details</DropdownMenuItem>
          {!dflt ? <DropdownMenuItem onSelect={onDefault}>Make it the default role</DropdownMenuItem> : null}
          {!creator && !dflt ? (
            <DropdownMenuItem tone="danger" onSelect={onDelete}>
              Delete role
            </DropdownMenuItem>
          ) : null}
        </DropdownMenuContent>
      </DropdownMenu>
    </th>
  )
}

/** Auth › Roles and permissions: one matrix, permissions down, roles across. */
export function AuthRoles() {
  const { project, loading } = useScopedProject()
  const slug = project?.slug ?? ''
  const roles = useAuthRoles(slug)
  const settings = useAuthSettings(slug)
  const putSettings = usePutAuthSettings(slug)
  const update = useUpdateAuthRole(slug)
  const del = useDeleteAuthRole(slug)
  const createPermission = useCreateAuthPermission(slug)
  const deletePermission = useDeleteAuthPermission(slug)
  const [draft, setDraft] = useState<Record<string, string[]>>({})
  const [making, setMaking] = useState(false)
  const [editing, setEditing] = useState<AuthRole | null>(null)
  const [feature, setFeature] = useState(false)
  const [deleting, setDeleting] = useState<AuthRole | null>(null)
  const [dropFeature, setDropFeature] = useState<string | null>(null)
  const [saving, setSaving] = useState(false)
  const [reviewing, setReviewing] = useState(false)
  if (loading || !project) return <PageSkeleton />
  if (settings.isLoadingError) return <LoadErrorPage title="Roles and permissions" error={settings.error} what="the settings" />
  if (settings.data && !settings.data.orgs.on) return <SingleOrgRoles project={project} settings={settings.data} />
  if (roles.isLoadingError) return <LoadErrorPage title="Roles and permissions" error={roles.error} what="the roles" />
  if (!roles.data || !settings.data) return <PageSkeleton />
  const r = roles.data
  const noun = nounOf(settings.data?.orgs)
  const permsOf = (role: AuthRole) => draft[role.key] ?? role.permissions
  const has = (role: AuthRole, p: string) => permsOf(role).includes(p)
  const changedRoles = r.roles.filter((x) => {
    const d = draft[x.key]
    if (!d) return false
    const a = new Set(x.permissions)
    return d.length !== a.size || d.some((p) => !a.has(p))
  })
  const changes = changedRoles.reduce((n, x) => {
    const a = new Set(x.permissions)
    const d = new Set(draft[x.key])
    return n + [...d].filter((p) => !a.has(p)).length + [...a].filter((p) => !d.has(p)).length
  }, 0)
  const toggle = (role: AuthRole, p: string) => {
    const cur = permsOf(role)
    setDraft({ ...draft, [role.key]: cur.includes(p) ? cur.filter((x) => x !== p) : [...cur, p] })
  }
  const features = new Map<string, { key: string; action: string }[]>()
  for (const p of r.permissions.filter((x) => !x.system)) {
    const { feature: f, action } = splitPermission(p.key)
    features.set(f, [...(features.get(f) ?? []), { key: p.key, action }])
  }
  const actionCount = [...features.values()].reduce((n, a) => n + a.length, 0)
  const creatorName = r.roles.find((x) => x.key === r.creator_role)?.name ?? r.creator_role
  const defaultName = r.roles.find((x) => x.key === r.default_role)?.name ?? r.default_role
  const allKeys = [...features.values()].flat().map((a) => a.key)
  const firstKey = allKeys.includes('devices:command') ? 'devices:command' : ([...allKeys].sort((a, b) => a.length - b.length)[0] ?? 'devices:command')
  const cols = r.roles.length
  const makeDefault = (role: AuthRole) =>
    settings.data &&
    void putSettings.mutateAsync({ ...settings.data, orgs: { ...settings.data.orgs, default_role: role.key } }).then(
      () => toast.success(`${role.name} is the default role`),
      (e: unknown) => toast.error('That didn’t work', errorMessage(e)),
    )

  const save = async () => {
    setSaving(true)
    try {
      for (const x of changedRoles) await update.mutateAsync({ key: x.key, body: { permissions: draft[x.key] } })
      setDraft({})
      setReviewing(false)
      toast.success(changedRoles.length === 1 ? `${changedRoles[0].name} is saved` : 'Roles are saved')
    } catch (e) {
      toast.error('That didn’t work', errorMessage(e))
    } finally {
      setSaving(false)
    }
  }

  // The first column stays in view when the roles run past the pane.
  const rowHead = 'sticky left-0 z-10 min-w-[136px] bg-card px-4 py-2.5 text-left font-normal @min-[560px]/pane:pl-7'
  const cell = (role: AuthRole, p: string, label: string, locked = false) => (
    <td key={role.key} className="px-1 py-2.5 text-center @min-[560px]/pane:px-3">
      <Checkbox
        aria-label={`${role.name}: ${label}`}
        checked={locked || has(role, p)}
        disabled={locked}
        onCheckedChange={() => toggle(role, p)}
      />
    </td>
  )
  const groupRow = (title: React.ReactNode, menu?: React.ReactNode) => (
    <tr className="bg-[color-mix(in_oklab,var(--ink)_3%,var(--card))]">
      <th scope="rowgroup" colSpan={cols + 1} className="border-y border-divider px-4 py-2 text-left font-normal">
        <div className="flex items-center justify-between gap-3">
          {title}
          {menu}
        </div>
      </th>
    </tr>
  )

  return (
    <div className="flex flex-col gap-6">
      <PageHeader
        title="Roles and permissions"
        description={`What each role may do inside ${noun.a}. Your backend checks them; Floor puts the role in every token.`}
        actions={
          <>
            <Button variant="secondary" onClick={() => setFeature(true)}>
              <PlusIcon className="size-4" aria-hidden="true" />
              New feature
            </Button>
            <Button
              onClick={() => setMaking(true)}
              disabled={r.roles.length >= MAX_ROLES}
              title={r.roles.length >= MAX_ROLES ? `A project can have ${MAX_ROLES} roles; delete one to make another` : undefined}
            >
              <PlusIcon className="size-4" aria-hidden="true" />
              New role
            </Button>
          </>
        }
      />
      <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
        <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-5">
          <Card className="gap-0 overflow-hidden p-0">
            <div className="flex flex-wrap items-start justify-between gap-3 border-b border-divider px-4 py-3.5">
              <div className="flex flex-col gap-0.5">
                <h2 className="m-0 text-[15px] font-medium text-heading">Permissions</h2>
                <span className="text-[13px] text-muted-foreground">
                  Tick what each role may do. A change reaches people within a minute, no redeploy.
                </span>
              </div>
              <span className="text-[13px] text-faint tabular-nums">
                {features.size} {features.size === 1 ? 'feature' : 'features'} · {actionCount} {actionCount === 1 ? 'action' : 'actions'} · {cols} of {MAX_ROLES} roles
              </span>
            </div>
            <div className="relative overflow-x-auto">
              <table className="w-full border-collapse text-[14px]">
                <thead>
                  <tr>
                    <th scope="col" className="sticky left-0 z-10 bg-card px-4 py-3 text-left align-bottom text-[12.5px] font-normal text-muted-foreground">
                      Permission
                    </th>
                    {r.roles.map((x) => (
                      <RoleHead
                        key={x.key}
                        role={x}
                        creator={x.key === r.creator_role}
                        dflt={x.key === r.default_role}
                        onEdit={() => setEditing(x)}
                        onDefault={() => makeDefault(x)}
                        onDelete={() => setDeleting(x)}
                      />
                    ))}
                  </tr>
                </thead>
                {features.size === 0 ? (
                  <tbody>
                    <tr>
                      <td colSpan={cols + 1} className="border-t border-divider px-4 py-4 text-[13.5px] text-subtle">
                        No features yet. Add one for each part of {project.name}, like devices with read and command.
                      </td>
                    </tr>
                  </tbody>
                ) : (
                  [...features.entries()].map(([f, actions]) => (
                    <tbody key={f}>
                      {groupRow(
                        <span className="font-mono text-[13px] text-muted-foreground">{f}</span>,
                        <span className="flex items-center gap-1">
                          <AddAction
                            onAdd={async (action) => {
                              await createPermission.mutateAsync({ key: `${f}:${action}` }).catch((e: unknown) => {
                                toast.error('That didn’t work', errorMessage(e))
                              })
                            }}
                          />
                          <DropdownMenu>
                            <DropdownMenuTrigger asChild>
                              <Button variant="ghost" size="icon" aria-label={`More for ${f}`}>
                                <EllipsisIcon className="size-4" aria-hidden="true" />
                              </Button>
                            </DropdownMenuTrigger>
                            <DropdownMenuContent align="end">
                              <DropdownMenuItem tone="danger" onSelect={() => setDropFeature(f)}>
                                Delete {f} from every role
                              </DropdownMenuItem>
                            </DropdownMenuContent>
                          </DropdownMenu>
                        </span>,
                      )}
                      {actions.map((a) => (
                        <tr key={a.key} className="border-divider [&:not(:last-child)]:border-b">
                          <th scope="row" className={`${rowHead} font-mono text-[13px] text-ink`} title={a.key}>
                            <span className="@max-[560px]/pane:sr-only">{f}:</span>
                            {a.action}
                          </th>
                          {r.roles.map((x) => cell(x, a.key, a.key))}
                        </tr>
                      ))}
                    </tbody>
                  ))
                )}
                <tbody>
                  {groupRow(
                    <span className="flex flex-col">
                      <span className="text-[13px] font-medium text-heading">Floor permissions</span>
                      <span className="text-[12.5px] text-faint">What Floor itself lets the role do in {noun.a}, through the auth API</span>
                    </span>,
                  )}
                  {SYSTEM_PERMISSIONS.map((p) => (
                    <tr key={p.key} className="border-divider [&:not(:last-child)]:border-b">
                      <th scope="row" className={rowHead}>
                        <span className="flex flex-col">
                          <span className="text-[13.5px] text-ink">{p.title}</span>
                          <span className="font-mono text-[12px] text-faint @max-[560px]/pane:hidden">{p.key}</span>
                        </span>
                      </th>
                      {r.roles.map((x) =>
                        cell(x, p.key, p.title, x.key === r.creator_role && ['sys:members:manage', 'sys:members:read', 'sys:profile:delete'].includes(p.key)),
                      )}
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
            <p className="m-0 border-t border-divider px-4 py-2.5 text-[12.5px] text-faint">
              The creator role always sees and manages members and may delete the {noun.one}, so someone can always run it.
            </p>
          </Card>

          <RoleChangesCard slug={slug} roles={r.roles} />

          <ProjectRolesCard
            project={project}
            title="Roles across the whole app"
            about={`For people who aren't tied to one ${noun.one}, like your own support staff. Your code says what these may do.`}
          />

          {changes > 0 ? (
            <Card className="sticky bottom-3 flex-row flex-wrap items-center gap-3 px-4 py-2.5 shadow-lg">
              <ClockIcon className="size-4 text-faint" aria-hidden="true" />
              <span className="flex-[1_1_200px] text-[13px] text-muted-foreground">
                {changes === 1 ? '1 unsaved change' : `${changes} unsaved changes`} to {changedRoles.map((x) => x.name).join(', ')}. You’ll see who it affects first.
              </span>
              <Button variant="secondary" size="sm" onClick={() => setDraft({})}>
                Discard
              </Button>
              <Button
                size="sm"
                disabled={saving}
                onClick={() => setReviewing(true)}
              >
                Review and save
              </Button>
            </Card>
          ) : null}
        </div>

        <aside className="rail">
          <section className="flex flex-col gap-3">
            <h3 className="m-0 text-[12px] font-medium text-faint">Who gets which role</h3>
            <dl className="m-0 flex flex-col gap-2.5">
              <RailRow label="Creator role">{creatorName}</RailRow>
              <RailRow label="Default role">{defaultName}</RailRow>
              <RailRow label="In tokens as">
                <code className="font-mono text-[13px]">org_role</code>
              </RailRow>
            </dl>
            <span className="text-[13px] text-faint">
              Whoever makes {noun.a} gets the creator role. People who join get the default. Change it from a role&apos;s menu.
            </span>
          </section>
          <section className="flex flex-col gap-3">
            <h3 className="m-0 text-[12px] font-medium text-faint">Check it in your backend</h3>
            <pre className="m-0 overflow-auto rounded-lg border border-divider bg-[color-mix(in_oklab,var(--ink)_3%,var(--card))] px-3.5 py-3 font-mono text-[12px] leading-relaxed text-ink">
              {`// 403 unless their role may
cx.require("${firstKey}")?;

if cx.can("${firstKey}") {
    // show the button
}`}
            </pre>
            <span className="text-[13px] text-faint">Both read the signed-in person&apos;s role in the {noun.one} they are using.</span>
          </section>
          <section className="flex flex-col gap-2">
            <h3 className="m-0 text-[12px] font-medium text-faint">Read more</h3>
            <a
              className="flex items-center gap-2 text-ink no-underline hover:underline"
              href="https://github.com/alihussnainrb/floor/blob/main/docs/auth.md#organizations"
              target="_blank"
              rel="noreferrer"
            >
              <BookOpenIcon className="size-4 text-faint" aria-hidden="true" />
              Roles in the auth docs
            </a>
          </section>
        </aside>
      </div>

      <ReviewRoles
        open={reviewing && changes > 0}
        onOpenChange={setReviewing}
        roles={r.roles}
        diffs={changedRoles.map((x) => diffOf(x, draft[x.key]))}
        saving={saving}
        onSave={() => void save()}
      />
      <NewRoleDialog slug={slug} roles={r} open={making} onOpenChange={setMaking} onMade={() => undefined} />
      {editing ? <DetailsDialog slug={slug} role={editing} onClose={() => setEditing(null)} /> : null}
      <NewFeatureDialog slug={slug} open={feature} onOpenChange={setFeature} onMade={() => undefined} />
      <ConfirmDialog
        open={!!deleting}
        onOpenChange={(o) => (o ? null : setDeleting(null))}
        title={`Delete ${deleting?.name ?? ''}?`}
        description={deleting && deleting.members > 0 ? `${deleting.members} members hold it: give them another role first.` : 'Pending invitations with this role go too.'}
        confirmLabel="Delete"
        destructive
        onConfirm={async () => {
          if (deleting) await del.mutateAsync(deleting.key)
          const { [deleting?.key ?? '']: _drop, ...rest } = draft
          setDraft(rest)
          setDeleting(null)
        }}
      />
      <ConfirmDialog
        open={!!dropFeature}
        onOpenChange={(o) => (o ? null : setDropFeature(null))}
        title={`Delete ${dropFeature ?? ''}?`}
        description={`Its permissions (${(features.get(dropFeature ?? '') ?? []).map((a) => a.key).join(', ')}) leave every role. A backend that checks them will refuse. You can undo it in Recent changes.`}
        confirmLabel="Delete"
        destructive
        onConfirm={async () => {
          for (const a of features.get(dropFeature ?? '') ?? []) await deletePermission.mutateAsync(a.key)
          setDropFeature(null)
          setDraft({})
        }}
      />
    </div>
  )
}
