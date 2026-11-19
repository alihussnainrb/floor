import { EllipsisIcon, PlusIcon } from 'lucide-react'
import { useState } from 'react'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { CopyBlock } from '@/components/CopyBlock'
import { PageHeader } from '@/components/layout/PageHeader'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent } from '@/components/ui/card'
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
import { cn, formatWhen } from '@/lib/utils'

const METHOD: Record<string, string> = {
  email_password: 'Email and password',
  username_password: 'Username and password',
  email_code: 'Email code',
  phone_code: 'Phone code',
}

function Stat({ label, value, warn }: { label: string; value: number | undefined; warn?: boolean }) {
  return (
    <Card>
      <CardContent className="flex flex-col gap-1">
        <span className="text-[13px] font-bold text-muted-foreground">{label}</span>
        <span className={cn('text-[26px] font-extrabold', warn && value ? 'text-warning' : 'text-heading')}>{value ?? '—'}</span>
      </CardContent>
    </Card>
  )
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
              <label htmlFor="au-role" className="font-semibold text-heading">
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
              <label className="flex items-center gap-2 text-sm">
                <Checkbox checked={send} onCheckedChange={(v) => setSend(v === true)} />
                Send the invite to their email or WhatsApp
              </label>
            ) : null}
            {create.error ? (
              <p className="m-0 text-[13px] text-destructive" role="alert">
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
        {update.error ? <p className="m-0 text-[13px] text-destructive">{errorMessage(update.error)}</p> : null}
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
        description={`The people who sign in to ${project.name}: its own list, apart from every other product's.`}
        actions={
          <Button onClick={() => setInviting(true)}>
            <PlusIcon className="size-4" aria-hidden="true" />
            Invite people
          </Button>
        }
      />
      <div className="grid grid-cols-2 gap-3.5 lg:grid-cols-4">
        <Stat label="Users" value={stats.data?.users} />
        <Stat label="Signed in this week" value={stats.data?.signed_in_week} />
        <Stat label="Invited, not joined" value={stats.data?.invited} />
        <Stat label="Failed sign-ins today" value={stats.data?.failed_today} warn />
      </div>

      <div className="flex flex-wrap items-center gap-3">
        <label htmlFor="au-search" className="sr-only">
          Search users
        </label>
        <Input
          id="au-search"
          type="search"
          className="min-w-[260px] flex-1"
          placeholder="Search by name, email, phone or username"
          value={q}
          onChange={(e) => setQ(e.target.value)}
        />
        <div role="group" aria-label="Status" className="flex flex-wrap gap-1.5">
          {[
            ['', 'All'],
            ['active', 'Active'],
            ['invited', 'Invited'],
            ['disabled', 'Disabled'],
          ].map(([v, l]) => (
            <button
              key={v}
              type="button"
              aria-pressed={status === v}
              onClick={() => setStatus(v)}
              className={cn(
                'h-[38px] cursor-pointer rounded-full border px-3.5 text-[13px]',
                status === v
                  ? 'border-accent-border bg-accent font-extrabold text-accent-foreground'
                  : 'border-input bg-white font-semibold text-foreground hover:bg-muted',
              )}
            >
              {l}
            </button>
          ))}
        </div>
      </div>

      <Card>
        {users.error ? (
          <CardContent>
            <p className="m-0 text-destructive">{errorMessage(users.error)}</p>
          </CardContent>
        ) : users.isPending ? (
          <CardContent>
            <p className="m-0 text-muted-foreground">Loading…</p>
          </CardContent>
        ) : users.data.users.length === 0 ? (
          <CardContent>
            <p className="m-0 text-subtle">
              {q || status ? 'Nobody matches.' : 'No users yet. Invite people, or turn on sign-ups in Sign-ups and sessions.'}
            </p>
          </CardContent>
        ) : (
          <Table stackBelow={760}>
            <TableHeader>
              <TableRow>
                <TableHead>Person</TableHead>
                <TableHead>Role</TableHead>
                <TableHead>Signs in with</TableHead>
                <TableHead>Status</TableHead>
                <TableHead>Last sign-in</TableHead>
                <TableHead>
                  <span className="sr-only">Actions</span>
                </TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {users.data.users.map((u) => {
                const who = u.name || u.email || u.username || u.phone || 'Someone'
                return (
                  <TableRow key={u.id}>
                    <TableCell>
                      <div className="flex flex-col">
                        <span className="font-extrabold text-ink">{who}</span>
                        <span className="text-[13px] text-muted-foreground">
                          {[u.email, u.username ? `username: ${u.username}` : null, u.phone].filter(Boolean).join(' · ')}
                        </span>
                      </div>
                    </TableCell>
                    <TableCell className="font-semibold">{u.role ?? <span className="text-muted-foreground">None</span>}</TableCell>
                    <TableCell>{u.last_method ? (METHOD[u.last_method] ?? u.last_method) : '—'}</TableCell>
                    <TableCell>{statusBadge(u)}</TableCell>
                    <TableCell className="text-subtle">{u.last_sign_in_at ? formatWhen(u.last_sign_in_at) : 'Never'}</TableCell>
                    <TableCell className="text-right">
                      <DropdownMenu>
                        <DropdownMenuTrigger asChild>
                          <Button variant="secondary" size="icon" aria-label={`More for ${who}`}>
                            <EllipsisIcon className="size-4" aria-hidden="true" />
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
                          <DropdownMenuItem className="text-destructive" onSelect={() => setDeleting(u)}>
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
      <p className="m-0 text-[13px] text-subtle">Disabling someone, or setting a password, ends their sessions. Each change is in the audit log.</p>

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
