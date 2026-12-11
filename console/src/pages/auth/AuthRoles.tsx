import { BookOpenIcon, CheckIcon, ClockIcon, EllipsisIcon, PlusIcon } from 'lucide-react'
import { useState } from 'react'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { PageHeader } from '@/components/layout/PageHeader'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import { Field, Input } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import { Switch } from '@/components/ui/switch'
import { toast } from '@/components/ui/toast'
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
import { cn } from '@/lib/utils'

import { nounOf, splitPermission, SYSTEM_PERMISSIONS } from './orgs-words'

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

/** A permission's chip: on when the role has it. */
function ActionChip({ label, on, onToggle }: { label: string; on: boolean; onToggle: () => void }) {
  return (
    <button
      type="button"
      role="checkbox"
      aria-checked={on}
      onClick={onToggle}
      className={cn(
        'flex h-8 cursor-pointer items-center gap-2 rounded-lg border px-2.5 font-mono text-[12.5px] transition-colors',
        on ? 'border-[color-mix(in_oklab,var(--primary)_45%,var(--border))] bg-accent text-ink' : 'border-border bg-transparent text-subtle hover:bg-active',
      )}
    >
      <span
        aria-hidden="true"
        className={cn('flex size-4 items-center justify-center rounded-[5px] border', on ? 'border-primary bg-primary text-primary-foreground' : 'border-input')}
      >
        {on ? <CheckIcon className="size-3" /> : null}
      </span>
      {label}
    </button>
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

/** Auth › Roles and permissions. */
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
  const [picked, setPicked] = useState<string | null>(null)
  const [draft, setDraft] = useState<{ key: string; perms: string[] } | null>(null)
  const [making, setMaking] = useState(false)
  const [editing, setEditing] = useState(false)
  const [feature, setFeature] = useState(false)
  const [deleting, setDeleting] = useState(false)
  const [dropFeature, setDropFeature] = useState<string | null>(null)
  if (loading || !project) return <p className="text-muted-foreground">Loading…</p>
  if (roles.error) return <p className="text-destructive">{errorMessage(roles.error)}</p>
  if (!roles.data) return <p className="text-muted-foreground">Loading…</p>
  const r = roles.data
  const noun = nounOf(settings.data?.orgs)
  const role = r.roles.find((x) => x.key === picked) ?? r.roles[0]
  if (!role) return <p className="text-muted-foreground">No roles yet.</p>
  const perms = draft?.key === role.key ? draft.perms : role.permissions
  const saved = new Set(role.permissions)
  const now = new Set(perms)
  const changes = [...now].filter((p) => !saved.has(p)).length + [...saved].filter((p) => !now.has(p)).length
  const toggle = (p: string) => {
    const next = now.has(p) ? perms.filter((x) => x !== p) : [...perms, p]
    setDraft({ key: role.key, perms: next })
  }
  const features = new Map<string, { key: string; action: string }[]>()
  for (const p of r.permissions.filter((x) => !x.system)) {
    const { feature: f, action } = splitPermission(p.key)
    features.set(f, [...(features.get(f) ?? []), { key: p.key, action }])
  }
  const isCreator = role.key === r.creator_role
  const isDefault = role.key === r.default_role

  const pick = (key: string) => {
    if (changes > 0 && !window.confirm('Discard the unsaved changes to this role?')) return
    setDraft(null)
    setPicked(key)
  }

  return (
    <>
      <PageHeader
        title="Roles and permissions"
        description={`What each role may do inside ${noun.a}. Changes need no redeploy.`}
        actions={
          <Button variant="secondary" asChild>
            <a href="https://github.com/alihussnainrb/floor/blob/main/docs/auth.md#organizations" target="_blank" rel="noreferrer">
              <BookOpenIcon className="size-4" aria-hidden="true" />
              Read about roles
            </a>
          </Button>
        }
      />
      <div className="flex flex-wrap items-start gap-4">
        <div className="flex flex-[1_1_300px] flex-col gap-4">
          <Card className="p-0">
            <CardHeader className="border-b border-divider">
              <div className="flex flex-col gap-0.5">
                <CardTitle>Roles</CardTitle>
                <CardDescription>Each member holds one in each {noun.one}.</CardDescription>
              </div>
            </CardHeader>
            <div role="listbox" aria-label="Roles" className="flex flex-col">
              {r.roles.map((x) => (
                <button
                  key={x.key}
                  type="button"
                  role="option"
                  aria-selected={x.key === role.key}
                  onClick={() => pick(x.key)}
                  className={cn(
                    'flex cursor-pointer flex-col gap-1 border-0 border-b border-l-2 border-divider border-l-transparent bg-transparent px-4 py-3 text-left hover:bg-active',
                    x.key === role.key && 'border-l-primary bg-active',
                  )}
                >
                  <span className="flex items-center justify-between gap-2">
                    <span className="flex items-center gap-2">
                      <span className="font-medium text-ink">{x.name}</span>
                      {x.key === r.creator_role ? <Badge tone="brand">Creator role</Badge> : null}
                      {x.key === r.default_role ? <Badge tone="neutral">Default role</Badge> : null}
                    </span>
                    <span className="text-[12.5px] text-faint tabular-nums">{x.members}</span>
                  </span>
                  <span className="font-mono text-[12px] text-faint">{x.key}</span>
                  {x.description ? <span className="text-[13px] text-muted-foreground">{x.description}</span> : null}
                </button>
              ))}
              <button
                type="button"
                onClick={() => setMaking(true)}
                disabled={r.roles.length >= MAX_ROLES}
                className="flex cursor-pointer items-center justify-between border-0 bg-transparent px-4 py-3 text-[13.5px] text-subtle hover:bg-active hover:text-ink disabled:cursor-not-allowed disabled:opacity-60"
              >
                <span className="flex items-center gap-2">
                  <PlusIcon className="size-4" aria-hidden="true" />
                  New role
                </span>
                <span className="text-[12.5px] text-faint">
                  {r.roles.length} of {MAX_ROLES}
                </span>
              </button>
            </div>
          </Card>
          <Card>
            <CardHeader>
              <CardTitle>Check it in your backend</CardTitle>
            </CardHeader>
            <CardContent>
              <pre className="m-0 overflow-auto rounded-lg border border-divider bg-[color-mix(in_oklab,var(--ink)_3%,var(--card))] px-3.5 py-3 font-mono text-[12.5px] leading-relaxed text-ink">
                {`#[post(signed_in)]
async fn dim(cx: Cx, …) -> Result<…> {
    cx.require("${[...features.values()][0]?.[0]?.key ?? 'devices:command'}")?;
    // only this ${noun.one}'s rows
    let org = cx.org_id()?;
    …
}`}
              </pre>
            </CardContent>
          </Card>
        </div>

        <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-4">
          <div className="flex flex-wrap items-start justify-between gap-3">
            <div className="flex flex-col gap-1">
              <div className="flex items-center gap-2.5">
                <h2 className="m-0 text-[20px] font-semibold tracking-[-0.015em] text-heading">{role.name}</h2>
                <Badge tone="neutral" className="font-mono">
                  {role.key}
                </Badge>
              </div>
              <span className="text-[13.5px] text-muted-foreground">
                {role.members} {role.members === 1 ? 'member' : 'members'} in {role.orgs} {role.orgs === 1 ? noun.one : noun.many} · {perms.length}{' '}
                {perms.length === 1 ? 'permission' : 'permissions'}
              </span>
            </div>
            <div className="flex flex-wrap gap-2">
              <Button variant="secondary" onClick={() => setEditing(true)}>
                Edit details
              </Button>
              {!isDefault && settings.data ? (
                <Button
                  variant="secondary"
                  disabled={putSettings.isPending}
                  onClick={() =>
                    settings.data &&
                    void putSettings
                      .mutateAsync({ ...settings.data, orgs: { ...settings.data.orgs, default_role: role.key } })
                      .then(
                        () => toast.success(`${role.name} is the default role`),
                        (e: unknown) => toast.error('That didn’t work', errorMessage(e)),
                      )
                  }
                >
                  Make default
                </Button>
              ) : null}
              {!isCreator && !isDefault ? (
                <Button variant="danger-outline" onClick={() => setDeleting(true)}>
                  Delete role
                </Button>
              ) : null}
            </div>
          </div>

          <Card className="p-0">
            <CardHeader className="border-b border-divider">
              <div className="flex flex-col gap-0.5">
                <CardTitle>Permissions</CardTitle>
                <CardDescription>
                  Your backend checks these with <code className="font-mono text-[12px]">cx.can(&quot;devices:command&quot;)</code>. Add a feature for each part of {project.name}.
                </CardDescription>
              </div>
              <Button variant="secondary" size="sm" onClick={() => setFeature(true)}>
                <PlusIcon className="size-4" aria-hidden="true" />
                New feature
              </Button>
            </CardHeader>
            {features.size === 0 ? (
              <CardContent>
                <p className="m-0 text-[13.5px] text-subtle">No features yet. Add one, like devices with read and command.</p>
              </CardContent>
            ) : (
              [...features.entries()].map(([f, actions]) => (
                <div key={f} className="flex flex-wrap items-center gap-x-6 gap-y-2.5 border-divider px-4 py-3 [&:not(:last-child)]:border-b">
                  <div className="flex w-[160px] flex-col">
                    <span className="text-[14px] font-medium text-heading capitalize">{f.replace(/[-_]/g, ' ')}</span>
                    <span className="font-mono text-[12px] text-faint">{f}:*</span>
                  </div>
                  <div className="flex flex-1 flex-wrap items-center gap-2" role="group" aria-label={`${f} permissions`}>
                    {actions.map((a) => (
                      <ActionChip key={a.key} label={a.action} on={now.has(a.key)} onToggle={() => toggle(a.key)} />
                    ))}
                    <AddAction
                      onAdd={async (action) => {
                        const p = await createPermission.mutateAsync({ key: `${f}:${action}` }).catch((e: unknown) => {
                          toast.error('That didn’t work', errorMessage(e))
                          return null
                        })
                        if (p) setDraft({ key: role.key, perms: [...perms, p.key] })
                      }}
                    />
                  </div>
                  <DropdownMenu>
                    <DropdownMenuTrigger asChild>
                      <Button variant="ghost" size="icon" aria-label={`More for ${f}`}>
                        <EllipsisIcon className="size-4" aria-hidden="true" />
                      </Button>
                    </DropdownMenuTrigger>
                    <DropdownMenuContent align="end">
                      <DropdownMenuItem className="text-destructive" onSelect={() => setDropFeature(f)}>
                        Delete {f} from every role
                      </DropdownMenuItem>
                    </DropdownMenuContent>
                  </DropdownMenu>
                </div>
              ))
            )}
          </Card>

          <Card className="p-0">
            <CardHeader className="border-b border-divider">
              <div className="flex flex-col gap-0.5">
                <CardTitle>Floor permissions</CardTitle>
                <CardDescription>What Floor itself lets this role do in {noun.a}, through the auth API.</CardDescription>
              </div>
            </CardHeader>
            <div className="grid md:grid-cols-2">
              {SYSTEM_PERMISSIONS.map((p, i) => {
                const locked = isCreator && ['sys:members:manage', 'sys:members:read', 'sys:profile:delete'].includes(p.key)
                return (
                  <div
                    key={p.key}
                    className={cn('flex items-center justify-between gap-3 border-divider px-4 py-3', i < SYSTEM_PERMISSIONS.length - 2 && 'border-b', i % 2 === 0 && 'md:border-r')}
                  >
                    <div className="flex flex-col">
                      <label htmlFor={`ar-${p.key}`} className="text-[14px] font-medium text-heading">
                        {p.title}
                      </label>
                      <span className="font-mono text-[12px] text-faint">{p.key}</span>
                    </div>
                    <Switch
                      id={`ar-${p.key}`}
                      checked={now.has(p.key)}
                      disabled={locked}
                      onCheckedChange={() => toggle(p.key)}
                    />
                  </div>
                )
              })}
            </div>
            {isCreator ? (
              <p className="m-0 border-t border-divider px-4 py-2.5 text-[12.5px] text-faint">
                The creator role always manages members and may delete the {noun.one}, so someone can always run it.
              </p>
            ) : null}
          </Card>

          {changes > 0 ? (
            <Card className="sticky bottom-3 flex-row flex-wrap items-center gap-3 px-4 py-2.5 shadow-lg">
              <ClockIcon className="size-4 text-faint" aria-hidden="true" />
              <span className="flex-1 text-[13px] text-muted-foreground">
                {changes === 1 ? '1 unsaved change' : `${changes} unsaved changes`}. Members get them at their next refresh.
              </span>
              <Button variant="secondary" size="sm" onClick={() => setDraft(null)}>
                Discard
              </Button>
              <Button
                size="sm"
                disabled={update.isPending}
                onClick={() =>
                  void update.mutateAsync({ key: role.key, body: { permissions: perms } }).then(
                    () => {
                      setDraft(null)
                      toast.success(`${role.name} is saved`)
                    },
                    (e: unknown) => toast.error('That didn’t work', errorMessage(e)),
                  )
                }
              >
                Save role
              </Button>
            </Card>
          ) : null}
        </div>
      </div>

      <NewRoleDialog slug={slug} roles={r} open={making} onOpenChange={setMaking} onMade={(k) => (setDraft(null), setPicked(k))} />
      {editing ? <DetailsDialog slug={slug} role={role} onClose={() => setEditing(false)} /> : null}
      <NewFeatureDialog slug={slug} open={feature} onOpenChange={setFeature} onMade={(keys) => setDraft({ key: role.key, perms: [...perms, ...keys] })} />
      <ConfirmDialog
        open={deleting}
        onOpenChange={setDeleting}
        title={`Delete ${role.name}?`}
        description={role.members > 0 ? `${role.members} members hold it: give them another role first.` : 'Pending invitations with this role go too.'}
        confirmLabel="Delete"
        onConfirm={async () => {
          await del.mutateAsync(role.key)
          setDeleting(false)
          setPicked(null)
          setDraft(null)
        }}
      />
      <ConfirmDialog
        open={!!dropFeature}
        onOpenChange={(o) => (o ? null : setDropFeature(null))}
        title={`Delete ${dropFeature ?? ''}?`}
        description={`Its permissions (${(features.get(dropFeature ?? '') ?? []).map((a) => a.key).join(', ')}) leave every role. A backend that checks them will refuse.`}
        confirmLabel="Delete"
        onConfirm={async () => {
          for (const a of features.get(dropFeature ?? '') ?? []) await deletePermission.mutateAsync(a.key)
          setDropFeature(null)
          setDraft(null)
        }}
      />
    </>
  )
}
