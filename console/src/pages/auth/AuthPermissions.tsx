import { ChevronDownIcon, LockIcon, PlusIcon, Trash2Icon } from 'lucide-react'
import { useState } from 'react'
import { Link } from 'react-router'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { RailSection } from '@/components/layout/Rail'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Checkbox } from '@/components/ui/checkbox'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Field, Input } from '@/components/ui/input'
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover'
import { SearchInput } from '@/components/ui/search-input'
import { Select } from '@/components/ui/select'
import { toast } from '@/components/ui/toast'
import type { AuthRole, AuthRoles, AuthSettings, Project } from '@/lib/api'
import { usePaneCrumb } from '@/lib/crumb'
import { paths } from '@/lib/paths'
import { useCreateAuthPermission, useDeleteAuthPermission } from '@/lib/queries'
import { cn, plural } from '@/lib/utils'

import { WithRoles } from './AuthRoles'
import { CREATOR_KEEPS, isSystem, keyOf, listed, matches, nounOf, people, permissionGroups, permissionTitle, sourceOf } from './orgs-words'
import { FormError, HasIt, RolesHeader, RoleSaveBar, useRoleDraft } from './role-parts'
import { FromCodeTag, SetInCode, SourceSection } from './role-source'

/** Roles and permissions › Permissions: every permission by every role. */
export function AuthPermissions() {
  usePaneCrumb('Permissions')
  return <WithRoles>{(p) => <Matrix {...p} />}</WithRoles>
}

function Matrix({ project, settings, roles }: { project: Project; settings: AuthSettings; roles: AuthRoles }) {
  const slug = project.slug
  const noun = nounOf(settings.orgs)
  const draft = useRoleDraft(slug, roles.roles)
  const del = useDeleteAuthPermission(slug)
  const [q, setQ] = useState('')
  const [feature, setFeature] = useState('')
  const [hidden, setHidden] = useState<string[]>([])
  /** The feature a new permission starts with; null while the dialog is shut. */
  const [adding, setAdding] = useState<string | null>(null)
  const [deleting, setDeleting] = useState<string | null>(null)
  const groups = permissionGroups(roles.permissions)
  const shown = groups
    .filter((g) => !feature || (g.feature ?? 'sys:') === feature)
    .map((g) => ({ ...g, permissions: g.permissions.filter((p) => matches(p, q)) }))
    .filter((g) => g.permissions.length > 0)
  const cols = roles.roles.filter((r) => !hidden.includes(r.key))
  const creator = roles.roles.find((r) => r.key === roles.creator_role)?.name ?? roles.creator_role
  const own = groups.some((g) => g.feature)
  const { decides, file } = sourceOf(roles)
  return (
    <div className="flex flex-col gap-6">
      <RolesHeader project={project} settings={settings} roles={roles} />
      <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
        <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-5">
          <SetInCode slug={slug} roles={roles} what="these roles" />
          <Card className="gap-0 overflow-hidden p-0">
            <div className="flex flex-wrap items-center gap-2 border-b border-divider px-4 py-3">
              <SearchInput aria-label="Search permissions" placeholder="Search permissions" value={q} onChange={(e) => setQ(e.target.value)} />
              <Select
                aria-label="Feature"
                pill
                value={feature}
                onValueChange={setFeature}
                options={[
                  { value: '', label: 'Every feature' },
                  ...groups.map((g) => ({ value: g.feature ?? 'sys:', label: g.feature ?? 'Floor permissions' })),
                ]}
              />
              <RolePicker roles={roles.roles} hidden={hidden} onChange={setHidden} />
              {decides ? (
                <span className="ml-auto max-sm:hidden">
                  <FromCodeTag />
                </span>
              ) : (
                <Button variant="secondary" size="sm" className="ml-auto" onClick={() => setAdding('')}>
                  <PlusIcon className="size-3.5" aria-hidden="true" />
                  New permission
                </Button>
              )}
            </div>
            {!own ? (
              <p className="m-0 border-b border-divider px-4 py-3.5 text-[14px] text-muted-foreground">
                {project.name} has no permissions of its own yet. Add one for each thing a role may do, like{' '}
                <code className="font-mono text-[13px]">devices:command</code>.
              </p>
            ) : null}
            {shown.length === 0 ? (
              <p className="m-0 px-4 py-4 text-[14px] text-subtle">No permission matches.</p>
            ) : (
              <div className="relative overflow-x-auto">
                <table className="w-full border-collapse text-[14px]">
                  <thead>
                    <tr className="align-bottom">
                      {/* The first column stays in view when the roles run past the pane. */}
                      <th
                        scope="col"
                        className="sticky left-0 z-10 min-w-[150px] bg-card px-4 py-2.5 text-left text-[12.5px] font-medium text-muted-foreground sm:min-w-[230px]"
                      >
                        Permission
                      </th>
                      {cols.map((r) => (
                        <th key={r.key} scope="col" className="min-w-[92px] px-2 py-2.5 text-center font-normal">
                          <Link
                            to={paths.authRole(slug, r.key)}
                            className="block text-[13.5px] font-medium text-heading no-underline hover:underline"
                          >
                            {r.name}
                          </Link>
                          <span className="block text-[12.5px] whitespace-nowrap text-faint tabular-nums">{people(r.members)}</span>
                        </th>
                      ))}
                    </tr>
                  </thead>
                  {shown.map((g) => (
                    <tbody key={g.feature ?? 'sys:'}>
                      <tr className="bg-[color-mix(in_oklab,var(--ink)_4%,var(--card))]">
                        <th scope="rowgroup" colSpan={cols.length + 1} className="border-y border-divider p-0 text-left font-normal">
                          <div className="sticky left-0 flex min-h-10 w-fit items-center gap-2 px-4 text-[13px] text-muted-foreground">
                            {g.feature ? (
                              <>
                                <span className="font-mono">{g.feature}</span>
                                {decides ? null : (
                                  <Button
                                    variant="ghost"
                                    size="sm"
                                    className="text-muted-foreground"
                                    aria-label={`Add an action to ${g.feature}`}
                                    onClick={() => setAdding(g.feature)}
                                  >
                                    <PlusIcon className="size-3.5" aria-hidden="true" />
                                    Action
                                  </Button>
                                )}
                              </>
                            ) : (
                              <span>
                                <span className="font-medium">Floor permissions</span>{' '}
                                <span className="text-faint">
                                  {decides ? '· not in your code, tick them here' : `· for managing the ${noun.one}`}
                                </span>
                              </span>
                            )}
                          </div>
                        </th>
                      </tr>
                      {g.permissions.map((p) => {
                        const title = permissionTitle(p)
                        return (
                          <tr key={p.key} className="group/row border-divider [&:not(:last-child)]:border-b">
                            <th scope="row" className="sticky left-0 z-10 bg-card px-4 py-2 text-left font-normal">
                              <span className="flex items-center gap-2">
                                <span className="flex min-w-0 flex-1 flex-col">
                                  {title ? <span className="text-heading">{title}</span> : null}
                                  <span
                                    className={cn(
                                      'font-mono [overflow-wrap:anywhere]',
                                      title ? 'text-[12.5px] text-faint' : 'text-[13px] text-heading',
                                    )}
                                  >
                                    {p.key.split(':').flatMap((part, i) => (i ? [':', <wbr key={i} />, part] : [part]))}
                                  </span>
                                </span>
                                {p.system || decides ? null : (
                                  <Button
                                    variant="ghost"
                                    size="icon"
                                    className="size-7 text-faint opacity-0 group-focus-within/row:opacity-100 group-hover/row:opacity-100 [@media(hover:none)]:opacity-100"
                                    aria-label={`Delete ${p.key}`}
                                    onClick={() => setDeleting(p.key)}
                                  >
                                    <Trash2Icon className="size-3.5" aria-hidden="true" />
                                  </Button>
                                )}
                              </span>
                            </th>
                            {cols.map((r) => {
                              if (decides && !isSystem(p.key)) {
                                const has = r.permissions.includes(p.key)
                                return (
                                  <td key={r.key} className="px-2 py-2 text-center">
                                    <HasIt on={has} label={`${r.name} ${has ? 'has' : 'doesn’t have'} ${p.key}`} />
                                  </td>
                                )
                              }
                              const change = draft.change(r, p.key)
                              const locked = r.key === roles.creator_role && CREATOR_KEEPS.includes(p.key)
                              return (
                                <td
                                  key={r.key}
                                  className={cn(
                                    'px-2 py-2 text-center',
                                    change === 'gets' && 'bg-success-bg shadow-[inset_0_0_0_1px_var(--success-border)]',
                                    change === 'loses' && 'bg-destructive-bg shadow-[inset_0_0_0_1px_var(--destructive-border)]',
                                  )}
                                >
                                  <Checkbox
                                    className="align-middle"
                                    aria-label={`${r.name}: ${title ?? p.key}`}
                                    checked={draft.permsOf(r).includes(p.key)}
                                    disabled={locked}
                                    onCheckedChange={() => draft.toggle(r, p.key)}
                                  />
                                </td>
                              )
                            })}
                          </tr>
                        )
                      })}
                    </tbody>
                  ))}
                </table>
              </div>
            )}
          </Card>
          <RoleSaveBar slug={slug} roles={roles} draft={draft} />
        </div>
        <aside aria-label="About permissions" className="rail">
          <RailSection title="Reading this table">
            <ul className="m-0 flex list-none flex-col gap-2 p-0 text-heading">
              {decides ? (
                <>
                  <li className="flex items-center gap-2.5">
                    <HasIt on label="A check" />
                    Has it, from your code
                  </li>
                  <li className="flex items-center gap-2.5">
                    <HasIt on={false} label="A dash" />
                    Doesn’t have it
                  </li>
                </>
              ) : null}
              <li className="flex items-center gap-2.5">
                <span aria-hidden="true" className="size-3.5 rounded-[4px] border border-success-border bg-success-bg" />
                Gets it when you save
              </li>
              <li className="flex items-center gap-2.5">
                <span aria-hidden="true" className="size-3.5 rounded-[4px] border border-destructive-border bg-destructive-bg" />
                Loses it when you save
              </li>
              <li className="flex items-start gap-2.5">
                <LockIcon className="mt-1 size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
                {creator} always keeps members and deleting, so someone can run each {noun.one}
              </li>
            </ul>
          </RailSection>
          <SourceSection project={project} settings={settings} roles={roles} />
          {decides ? (
            <RailSection title="New permissions">
              <p className="m-0 text-[13px] text-muted-foreground">
                Add them in {file}, like{' '}
                <code className="font-mono">{file.endsWith('.ts') ? "'zones:edit': ['admin']" : 'zones: { edit: [admin] }'}</code>. The ones that name{' '}
                {noun.a} role show here after the deploy.
              </p>
            </RailSection>
          ) : (
            <RailSection title="Permissions">
              <p className="m-0 text-[13px] text-muted-foreground">
                Name them feature:action, like <code className="font-mono">devices:command</code>. Floor&apos;s own{' '}
                <code className="font-mono">sys:</code> permissions decide who may manage {noun.a}.
              </p>
            </RailSection>
          )}
          <RailSection title="Many roles?">
            <p className="m-0 text-[13px] text-muted-foreground">Pick which roles show, or open one role to see its list.</p>
          </RailSection>
        </aside>
      </div>
      {adding !== null ? <NewPermissionDialog slug={slug} feature={adding} onClose={() => setAdding(null)} /> : null}
      <ConfirmDialog
        open={!!deleting}
        onOpenChange={(o) => (o ? null : setDeleting(null))}
        title={`Delete ${deleting ?? ''}?`}
        description={<DeleteNote permission={deleting ?? ''} roles={roles.roles} />}
        confirmLabel="Delete"
        onConfirm={async () => {
          if (!deleting) return
          await del.mutateAsync(deleting)
          for (const r of roles.roles) if (draft.change(r, deleting)) draft.toggle(r, deleting)
        }}
      />
    </div>
  )
}

function DeleteNote({ permission, roles }: { permission: string; roles: AuthRole[] }) {
  const had = roles.filter((r) => r.permissions.includes(permission))
  return (
    <>
      {had.length > 0 ? `${listed(had.map((r) => r.name))} ${had.length === 1 ? 'loses' : 'lose'} it.` : 'No role has it.'} A backend that checks it
      will refuse. You can undo this in Changes.
    </>
  )
}

/** Which roles the table has columns for. */
function RolePicker({ roles, hidden, onChange }: { roles: AuthRole[]; hidden: string[]; onChange: (hidden: string[]) => void }) {
  const n = roles.length - hidden.filter((h) => roles.some((r) => r.key === h)).length
  return (
    <Popover>
      <PopoverTrigger
        render={
          <Button variant="secondary" size="sm" className="font-normal">
            {plural(n, 'role')} shown
            <ChevronDownIcon className="size-3.5 text-faint" aria-hidden="true" />
          </Button>
        }
      />
      <PopoverContent align="start" className="flex max-h-[320px] w-60 flex-col overflow-auto p-1.5">
        {roles.map((r) => {
          const on = !hidden.includes(r.key)
          return (
            <label
              key={r.key}
              className="flex cursor-pointer items-center gap-2.5 rounded-md px-2.5 py-1.5 text-[13.5px] text-heading hover:bg-active"
            >
              {/* The last one stays: a table with no roles says nothing. */}
              <Checkbox
                checked={on}
                disabled={on && n === 1}
                onCheckedChange={() => onChange(on ? [...hidden, r.key] : hidden.filter((h) => h !== r.key))}
              />
              <span className="truncate">{r.name}</span>
            </label>
          )
        })}
      </PopoverContent>
    </Popover>
  )
}

function NewPermissionDialog({ slug, feature, onClose }: { slug: string; feature: string; onClose: () => void }) {
  const create = useCreateAuthPermission(slug)
  const [f, setF] = useState(feature)
  const [action, setAction] = useState('')
  const [name, setName] = useState('')
  const [fk, ak] = [keyOf(f), keyOf(action)]
  return (
    <Dialog open onOpenChange={(o) => (o ? null : onClose())}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>New permission</DialogTitle>
          <DialogDescription>One thing people may do in your product. No role has it until you tick it.</DialogDescription>
        </DialogHeader>
        <form
          id="ap-new"
          className="flex flex-col gap-3"
          onSubmit={(e) => {
            e.preventDefault()
            void create.mutateAsync({ key: `${fk}:${ak}`, name: name.trim() }).then(
              (p) => {
                toast.success(`${p.key} is added`)
                onClose()
              },
              () => undefined,
            )
          }}
        >
          <div className="grid gap-3 sm:grid-cols-2">
            <Field label="Feature" htmlFor="ap-feature">
              <Input
                id="ap-feature"
                className="font-mono"
                value={f}
                onChange={(e) => setF(e.target.value)}
                placeholder="devices"
                autoComplete="off"
                required
              />
            </Field>
            <Field label="Action" htmlFor="ap-action">
              <Input
                id="ap-action"
                className="font-mono"
                value={action}
                onChange={(e) => setAction(e.target.value)}
                placeholder="command"
                autoComplete="off"
                autoFocus={!!feature}
                required
              />
            </Field>
          </div>
          <Field
            label="What it lets people do"
            htmlFor="ap-name"
            hint={
              fk && ak ? (
                <>
                  Your backend checks <code className="font-mono">{`${fk}:${ak}`}</code>
                </>
              ) : (
                'Shown here beside its key'
              )
            }
          >
            <Input
              id="ap-name"
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder="Send commands to devices"
              maxLength={60}
              autoComplete="off"
            />
          </Field>
          <FormError error={create.error} />
        </form>
        <DialogFooter>
          <Button variant="ghost" onClick={onClose}>
            Cancel
          </Button>
          <Button type="submit" form="ap-new" disabled={create.isPending || !fk || !ak}>
            Add permission
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
