import { EllipsisIcon, SearchIcon, UserPlusIcon } from 'lucide-react'
import { useState } from 'react'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { CopyBlock } from '@/components/CopyBlock'
import { PageHeader } from '@/components/layout/PageHeader'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Checkbox } from '@/components/ui/checkbox'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { Field, Input } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { toast } from '@/components/ui/toast'
import { type AuthUser, errorMessage } from '@/lib/api'
import {
  useAuthOrgs,
  useAuthStats,
  useAuthUsers,
  useCreateAuthUser,
  useDeleteAuthUser,
  useEndAuthSessions,
  useProjectRoles,
  useSendAuthReset,
  useUpdateAuthUser,
} from '@/lib/queries'
import { useScopedProject } from '@/lib/scope'
import { cn, formatAgo } from '@/lib/utils'

const METHOD: Record<string, string> = {
  email_password: 'Email and password',
  username_password: 'Username and password',
  email_code: 'Email code',
  phone_code: 'Phone code',
}

function statusBadge(u: AuthUser) {
  if (u.status === 'invited') return <Badge tone="info">Invited</Badge>
  if (u.status === 'disabled') return <Badge tone="neutral">Disabled</Badge>
  return <Badge tone="success">Active</Badge>
}

function InviteDialog({ slug, open, onOpenChange }: { slug: string; open: boolean; onOpenChange: (o: boolean) => void }) {
  const roles = useProjectRoles(slug)
  const create = useCreateAuthUser(slug)
  const [email, setEmail] = useState('')
  const [username, setUsername] = useState('')
  const [phone, setPhone] = useState('')
  const [name, setName] = useState('')
  const [role, setRole] = useState('')
  const [password, setPassword] = useState('')
  const [send, setSend] = useState(true)
  const [link, setLink] = useState<string | null>(null)
  const reset = () => {
    setEmail('')
    setUsername('')
    setPhone('')
    setName('')
    setRole('')
    setPassword('')
    setSend(true)
    setLink(null)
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
          <DialogTitle>{link ? 'Invited' : 'Invite people'}</DialogTitle>
          <DialogDescription>
            {link
              ? 'They set a password (or confirm) with this link. It works once.'
              : 'Give at least an email, a username or a phone number. Without a password they get an invite link.'}
          </DialogDescription>
        </DialogHeader>
        {link ? (
          <CopyBlock text={link} label="the invite link" />
        ) : (
          <form
            id="au-invite"
            className="flex flex-col gap-3"
            onSubmit={async (e) => {
              e.preventDefault()
              const r = await create
                .mutateAsync({
                  email: email.trim() || undefined,
                  username: username.trim() || undefined,
                  phone: phone.trim() || undefined,
                  name: name.trim(),
                  role: role || undefined,
                  password: password || undefined,
                  send_invite: send,
                })
                .catch(() => null)
              if (!r) return
              if (r.invite_url) setLink(r.invite_url)
              else {
                toast.success(`${r.user.name || r.user.username || r.user.email} can sign in`)
                onOpenChange(false)
                reset()
              }
            }}
          >
            <Field label="Name" htmlFor="au-name">
              <Input id="au-name" value={name} onChange={(e) => setName(e.target.value)} autoComplete="off" />
            </Field>
            <Field label="Email" htmlFor="au-email">
              <Input id="au-email" type="email" value={email} onChange={(e) => setEmail(e.target.value)} autoComplete="off" />
            </Field>
            <div className="grid gap-3 sm:grid-cols-2">
              <Field label="Username" htmlFor="au-username" hint="For a shared device">
                <Input id="au-username" value={username} onChange={(e) => setUsername(e.target.value)} autoComplete="off" />
              </Field>
              <Field label="Phone" htmlFor="au-phone" hint="+923001234567">
                <Input id="au-phone" type="tel" value={phone} onChange={(e) => setPhone(e.target.value)} autoComplete="off" />
              </Field>
            </div>
            <div className="flex flex-col gap-1.5">
              <label htmlFor="au-role" className="font-medium text-heading">
                Role
              </label>
              <Select
                id="au-role"
                value={role}
                onValueChange={setRole}
                options={[{ value: '', label: 'No role yet' }, ...(roles.data ?? []).map((r) => ({ value: r.role, label: r.role }))]}
              />
            </div>
            <Field label="Password" htmlFor="au-password" hint="Leave empty to invite them instead">
              <Input id="au-password" type="password" value={password} onChange={(e) => setPassword(e.target.value)} autoComplete="new-password" />
            </Field>
            {!password ? (
              <label className="flex items-center gap-2 text-[15px]">
                <Checkbox checked={send} onCheckedChange={(v) => setSend(v === true)} />
                Send the invite to their email or phone (SMS)
              </label>
            ) : null}
            {create.error ? (
              <p className="m-0 text-[14px] text-destructive" role="alert">
                {errorMessage(create.error)}
              </p>
            ) : null}
          </form>
        )}
        <DialogFooter>
          {link ? (
            <Button
              onClick={() => {
                onOpenChange(false)
                reset()
              }}
            >
              Done
            </Button>
          ) : (
            <Button type="submit" form="au-invite" disabled={create.isPending}>
              {create.isPending ? 'Inviting…' : password ? 'Add' : 'Invite'}
            </Button>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

function RoleDialog({ slug, user, onClose }: { slug: string; user: AuthUser | null; onClose: () => void }) {
  const roles = useProjectRoles(slug)
  const update = useUpdateAuthUser(slug)
  const [role, setRole] = useState<string | null>(null)
  if (!user) return null
  const value = role ?? user.role ?? ''
  return (
    <Dialog open onOpenChange={(o) => (o ? null : onClose())}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Change {user.name || user.email || user.username}&apos;s role</DialogTitle>
          <DialogDescription>It applies from their next token, within the hour.</DialogDescription>
        </DialogHeader>
        <Select
          aria-label="Role"
          value={value}
          onValueChange={setRole}
          options={[{ value: '', label: 'No role' }, ...(roles.data ?? []).map((r) => ({ value: r.role, label: r.role }))]}
        />
        {update.error ? <p className="m-0 text-[14px] text-destructive">{errorMessage(update.error)}</p> : null}
        <DialogFooter>
          <Button variant="secondary" onClick={onClose}>
            Cancel
          </Button>
          <Button
            disabled={update.isPending}
            onClick={async () => {
              const ok = await update.mutateAsync({ id: user.id, body: { role: value || null } }).then(() => true, () => false)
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

/** Auth › Users: the project's own users. */
export function AuthUsers() {
  const { project, loading } = useScopedProject()
  const slug = project?.slug ?? ''
  const [q, setQ] = useState('')
  const [status, setStatus] = useState('')
  const users = useAuthUsers(slug, { q, status })
  const stats = useAuthStats(slug)
  const update = useUpdateAuthUser(slug)
  const del = useDeleteAuthUser(slug)
  const end = useEndAuthSessions(slug)
  const reset = useSendAuthReset(slug)
  const [inviting, setInviting] = useState(false)
  const [roleFor, setRoleFor] = useState<AuthUser | null>(null)
  const [deleting, setDeleting] = useState<AuthUser | null>(null)
  const orgs = useAuthOrgs(slug, {})
  const orgList = orgs.data?.orgs ?? []
  const orgCount = orgList.length
  const orgName = new Map(orgList.flatMap((o) => [[o.id, o.name] as const, [o.slug, o.name] as const]))
  if (loading || !project) return <p className="text-muted-foreground">Loading…</p>

  const run = async (label: string, p: Promise<unknown>) => {
    try {
      await p
      toast.success(label)
    } catch (e) {
      toast.error('That didn’t work', errorMessage(e))
    }
  }

  return (
    <>
      <PageHeader
        title="Users"
        description={`People who sign in to ${project.name}${project.name.endsWith('s') ? "'" : "'s"} dashboard and apps. Not your Floor team.`}
        actions={
          <Button onClick={() => setInviting(true)}>
            <UserPlusIcon className="size-4" aria-hidden="true" />
            Add a person
          </Button>
        }
      />
      <section aria-label="User numbers" className="grid grid-cols-[repeat(auto-fit,minmax(150px,1fr))] overflow-hidden rounded-xl border border-border">
        {[
          { label: 'Users', value: stats.data?.users, note: orgCount ? `In ${orgCount} organization${orgCount === 1 ? '' : 's'}` : 'Everyone who can sign in' },
          {
            label: 'Signed in this week',
            value: stats.data?.signed_in_week,
            note: stats.data?.users ? `${Math.round((100 * stats.data.signed_in_week) / stats.data.users)}% of everyone` : '—',
          },
          { label: 'Invited, not joined', value: stats.data?.invited, note: stats.data?.invited ? 'Their invite links still work' : 'No open invites' },
          { label: 'Failed sign-ins today', value: stats.data?.failed_today, note: stats.data?.failed_today ? 'Wrong codes or passwords' : 'None today', warn: true },
        ].map((t) => (
          <div key={t.label} className="flex flex-col gap-1.5 border-divider px-5 pt-3.5 pb-3 [&:not(:last-child)]:border-r">
            <div className="text-[12.5px] text-muted-foreground">{t.label}</div>
            <div className={cn('text-[22px] leading-tight font-semibold tracking-[-0.02em] tabular-nums', t.warn && t.value ? 'text-warning' : 'text-ink')}>
              {t.value == null ? '—' : t.value.toLocaleString('en-GB')}
            </div>
            <div className="text-[12.5px] text-faint">{t.note}</div>
          </div>
        ))}
      </section>

      <Card className="gap-0 overflow-hidden p-0">
        <div className="flex flex-wrap items-center gap-2.5 border-b border-divider px-5 py-3">
          <label htmlFor="au-search" className="relative min-w-[240px] flex-[1_1_320px]">
            <span className="sr-only">Search users</span>
            <SearchIcon className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-muted-foreground" aria-hidden="true" />
            <Input
              id="au-search"
              type="search"
              className="h-9 rounded-full pl-9"
              placeholder="Search by name, email, phone or username"
              value={q}
              onChange={(e) => setQ(e.target.value)}
            />
          </label>
          <Select
            aria-label="Status"
            value={status || 'all'}
            onValueChange={(v) => setStatus(v === 'all' ? '' : v)}
            options={[
              { value: 'all', label: 'Every status' },
              { value: 'active', label: 'Active' },
              { value: 'invited', label: 'Invited' },
              { value: 'disabled', label: 'Disabled' },
            ]}
            className="h-9 min-w-40"
          />
          <span className="ml-auto text-[13.5px] text-muted-foreground tabular-nums">
            {users.data ? `${users.data.users.length.toLocaleString('en-GB')}${users.data.next ? '+' : ''} ${users.data.users.length === 1 ? 'person' : 'people'}` : ''}
          </span>
        </div>
        {users.error ? (
          <p className="m-0 px-5 py-4 text-destructive">{errorMessage(users.error)}</p>
        ) : users.isPending ? (
          <div className="m-5 h-24 animate-pulse rounded-md bg-muted" />
        ) : users.data.users.length === 0 ? (
          <p className="m-0 px-5 py-4 text-[14px] text-subtle">
            {q || status ? 'Nobody matches.' : 'No users yet. Add someone, or turn on sign-ups in Sign-ups and sessions.'}
          </p>
        ) : (
          <Table stackBelow={760} className="text-[14px]">
            <TableHeader>
              <TableRow>
                <TableHead className="pl-5">Person</TableHead>
                <TableHead>Role</TableHead>
                <TableHead>Organization</TableHead>
                <TableHead>Signs in with</TableHead>
                <TableHead>Status</TableHead>
                <TableHead>Last sign-in</TableHead>
                <TableHead className="pr-5">
                  <span className="sr-only">Actions</span>
                </TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {users.data.users.map((u) => {
                const who = u.name || u.email || u.username || u.phone || 'Someone'
                const initials = who
                  .split(/[\s@._-]+/)
                  .filter(Boolean)
                  .slice(0, 2)
                  .map((w) => w[0]!.toUpperCase())
                  .join('')
                return (
                  <TableRow key={u.id}>
                    <TableCell className="pl-5">
                      <div className="flex items-center gap-3">
                        <span aria-hidden="true" className="grid size-7 shrink-0 place-items-center rounded-full border border-border bg-inner text-[10.5px] font-medium text-muted-foreground">
                          {initials}
                        </span>
                        <div className="flex min-w-0 flex-col">
                          <span className="font-medium text-ink">{who}</span>
                          <span className="truncate text-[13px] text-muted-foreground">{u.email || u.phone || u.username || ''}</span>
                        </div>
                      </div>
                    </TableCell>
                    <TableCell>{u.role ? u.role.charAt(0).toUpperCase() + u.role.slice(1) : <span className="text-muted-foreground">None</span>}</TableCell>
                    <TableCell>{u.org ? (orgName.get(u.org) ?? u.org) : <span className="text-muted-foreground">—</span>}</TableCell>
                    <TableCell>{u.last_method ? (METHOD[u.last_method] ?? u.last_method) : <span className="text-muted-foreground">—</span>}</TableCell>
                    <TableCell>{statusBadge(u)}</TableCell>
                    <TableCell className="whitespace-nowrap text-muted-foreground">{u.last_sign_in_at ? formatAgo(u.last_sign_in_at) : 'Not yet'}</TableCell>
                    <TableCell className="w-12 py-1.5 pr-4 text-right">
                      <DropdownMenu>
                        <DropdownMenuTrigger asChild>
                          <Button variant="ghost" size="icon" aria-label={`More for ${who}`}>
                            <EllipsisIcon className="size-[18px]" aria-hidden="true" />
                          </Button>
                        </DropdownMenuTrigger>
                        <DropdownMenuContent align="end">
                          <DropdownMenuItem onSelect={() => setRoleFor(u)}>Change role</DropdownMenuItem>
                          {u.email && u.status === 'active' ? (
                            <DropdownMenuItem onSelect={() => void run(`A reset link went to ${u.email}`, reset.mutateAsync(u.id))}>
                              Send a password reset
                            </DropdownMenuItem>
                          ) : null}
                          <DropdownMenuItem onSelect={() => void run(`${who} is signed out everywhere`, end.mutateAsync(u.id))}>
                            End their sessions
                          </DropdownMenuItem>
                          {u.status === 'disabled' ? (
                            <DropdownMenuItem
                              onSelect={() => void run(`${who} can sign in again`, update.mutateAsync({ id: u.id, body: { status: 'active' } }))}
                            >
                              Enable
                            </DropdownMenuItem>
                          ) : u.status === 'active' ? (
                            <DropdownMenuItem
                              onSelect={() => void run(`${who} is disabled`, update.mutateAsync({ id: u.id, body: { status: 'disabled' } }))}
                            >
                              Disable
                            </DropdownMenuItem>
                          ) : null}
                          <DropdownMenuSeparator />
                          <DropdownMenuItem tone="danger" onSelect={() => setDeleting(u)}>
                            Delete
                          </DropdownMenuItem>
                        </DropdownMenuContent>
                      </DropdownMenu>
                    </TableCell>
                  </TableRow>
                )
              })}
            </TableBody>
          </Table>
        )}
      </Card>
      <p className="m-0 text-[13px] text-muted-foreground">Disabling someone, or setting a password, ends their sessions. Each change is in the audit log.</p>

      <InviteDialog slug={slug} open={inviting} onOpenChange={setInviting} />
      {roleFor ? <RoleDialog slug={slug} user={roleFor} onClose={() => setRoleFor(null)} /> : null}
      <ConfirmDialog
        open={!!deleting}
        onOpenChange={(o) => (o ? null : setDeleting(null))}
        title={`Delete ${deleting?.name || deleting?.email || deleting?.username || 'this user'}?`}
        description="Their account and sessions go. They can't sign in, and an invite or sign-up would make a new account."
        confirmLabel="Delete"
        onConfirm={async () => {
          if (deleting) await del.mutateAsync(deleting.id)
          setDeleting(null)
        }}
      />
    </>
  )
}
