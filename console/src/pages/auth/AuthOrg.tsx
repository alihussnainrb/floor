import { CopyIcon, EllipsisIcon, GlobeIcon, MailIcon, PlusIcon, SearchIcon } from 'lucide-react'
import { useMemo, useState } from 'react'
import { Link, useNavigate, useParams } from 'react-router'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { CopyBlock } from '@/components/CopyBlock'
import { DetailState } from '@/components/layout/DetailState'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Checkbox } from '@/components/ui/checkbox'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuSeparator, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import { Field, Input, Textarea } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { toast } from '@/components/ui/toast'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import { PageSkeleton } from '@/components/ui/skeleton'
import { type AuthMember, type AuthOrg as Org, type AuthOrgDomain, type AuthOrgInvitation, errorMessage } from '@/lib/api'
import { paths } from '@/lib/paths'
import {
  useAddAuthDomain,
  useAddAuthMember,
  useAuthDomains,
  useAuthInvitations,
  useAuthMembers,
  useAuthOrg,
  useAuthRoles,
  useAuthSettings,
  useAuthUsers,
  useDeleteAuthDomain,
  useDeleteAuthOrg,
  useInviteAuthMember,
  useRemoveAuthMember,
  useRevokeAuthInvitation,
  useUpdateAuthDomain,
  useUpdateAuthMember,
  useUpdateAuthOrg,
} from '@/lib/queries'
import { useScopedProject } from '@/lib/scope'
import { cn, daysUntil, formatDate, formatWhen } from '@/lib/utils'

import { JsonBlock, OrgAvatar, PersonChip } from './orgs-shared'
import { joinedBy, nounOf } from './orgs-words'

type Run = (label: string, p: Promise<unknown>) => Promise<void>

const run: Run = async (label, p) => {
  try {
    await p
    toast.success(label)
  } catch (e) {
    toast.error('That didn’t work', errorMessage(e))
  }
}

function roleOptions(roles: { key: string; name: string }[] | undefined) {
  return (roles ?? []).map((r) => ({ value: r.key, label: r.key }))
}

// --- dialogs ---------------------------------------------------------------------------------------

function InviteDialog({ slug, org, open, onOpenChange }: { slug: string; org: Org; open: boolean; onOpenChange: (o: boolean) => void }) {
  const roles = useAuthRoles(slug)
  const invite = useInviteAuthMember(slug)
  const [email, setEmail] = useState('')
  const [role, setRole] = useState('')
  const [send, setSend] = useState(true)
  const [link, setLink] = useState<string | null>(null)
  const reset = () => {
    setEmail('')
    setRole('')
    setSend(true)
    setLink(null)
    invite.reset()
  }
  const close = () => {
    onOpenChange(false)
    reset()
  }
  return (
    <Dialog open={open} onOpenChange={(o) => (o ? onOpenChange(o) : close())}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{link ? 'Invited' : `Invite to ${org.name}`}</DialogTitle>
          <DialogDescription>
            {link
              ? 'The link signs them in and makes them a member (with an account if they have none). It works once.'
              : 'They join with this role when they accept. Someone signed in with that email can also accept it in your app.'}
          </DialogDescription>
        </DialogHeader>
        {link ? (
          <CopyBlock text={link} label="the invitation link" />
        ) : (
          <form
            id="ao-invite"
            className="flex flex-col gap-3"
            onSubmit={async (e) => {
              e.preventDefault()
              const r = await invite
                .mutateAsync({
                  org: org.id,
                  email: email.trim(),
                  role: role || undefined,
                  send,
                })
                .catch(() => null)
              if (!r) return
              if (r.url && !send) setLink(r.url)
              else {
                toast.success(send ? `An invitation went to ${r.invitation.email}` : `${r.invitation.email} is invited`)
                close()
              }
            }}
          >
            <Field label="Email" htmlFor="ao-inv-email">
              <Input id="ao-inv-email" type="email" value={email} onChange={(e) => setEmail(e.target.value)} autoComplete="off" required />
            </Field>
            <div className="flex flex-col gap-1.5">
              <label htmlFor="ao-inv-role" className="font-medium text-heading">
                Role
              </label>
              <Select
                id="ao-inv-role"
                value={role || roles.data?.default_role || ''}
                onValueChange={setRole}
                options={roleOptions(roles.data?.roles)}
              />
            </div>
            <label className="flex items-center gap-2 text-[14px]">
              <Checkbox checked={send} onCheckedChange={(v) => setSend(v === true)} />
              Email it to them (off: you get the link to pass on)
            </label>
            {invite.error ? (
              <p className="m-0 text-[14px] text-destructive" role="alert">
                {errorMessage(invite.error)}
              </p>
            ) : null}
          </form>
        )}
        <DialogFooter>
          {link ? (
            <Button onClick={close}>Done</Button>
          ) : (
            <Button type="submit" form="ao-invite" disabled={invite.isPending || !email.trim()}>
              <MailIcon className="size-4" aria-hidden="true" />
              {invite.isPending ? 'Inviting…' : 'Invite'}
            </Button>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

function AddUserDialog({
  slug,
  org,
  members,
  open,
  onOpenChange,
}: {
  slug: string
  org: Org
  members: AuthMember[]
  open: boolean
  onOpenChange: (o: boolean) => void
}) {
  const roles = useAuthRoles(slug)
  const [q, setQ] = useState('')
  const users = useAuthUsers(slug, { q, status: 'active' })
  const add = useAddAuthMember(slug)
  const [user, setUser] = useState('')
  const [role, setRole] = useState('')
  const inIt = new Set(members.map((m) => m.user.id))
  const candidates = (users.data?.users ?? []).filter((u) => !inIt.has(u.id))
  const close = () => {
    onOpenChange(false)
    setQ('')
    setUser('')
    setRole('')
    add.reset()
  }
  return (
    <Dialog open={open} onOpenChange={(o) => (o ? onOpenChange(o) : close())}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Add a user to {org.name}</DialogTitle>
          <DialogDescription>Someone who already has an account. They&apos;re a member at once, without an invitation.</DialogDescription>
        </DialogHeader>
        <div className="flex flex-col gap-3">
          <Field label="Find them" htmlFor="ao-add-q">
            <Input id="ao-add-q" type="search" value={q} onChange={(e) => setQ(e.target.value)} placeholder="Name, email or username" />
          </Field>
          <div role="listbox" aria-label="Users" className="flex max-h-56 flex-col overflow-auto rounded-lg border border-border">
            {candidates.length === 0 ? (
              <p className="m-0 px-3 py-2.5 text-[13px] text-subtle">{users.isPending ? 'Loading…' : 'Nobody to add.'}</p>
            ) : (
              candidates.slice(0, 30).map((u) => (
                <button
                  key={u.id}
                  type="button"
                  role="option"
                  aria-selected={user === u.id}
                  onClick={() => setUser(u.id)}
                  className={cn(
                    'flex cursor-pointer items-center gap-2.5 border-0 border-b border-divider bg-transparent px-3 py-2 text-left last:border-b-0 hover:bg-active',
                    user === u.id && 'bg-accent',
                  )}
                >
                  <PersonChip name={u.name || u.email || '?'} />
                  <span className="flex min-w-0 flex-col">
                    <span className="truncate text-[13.5px] text-ink">{u.name || u.email || u.username}</span>
                    <span className="truncate text-[12px] text-faint">{u.email ?? u.username ?? u.phone}</span>
                  </span>
                </button>
              ))
            )}
          </div>
          <div className="flex flex-col gap-1.5">
            <label htmlFor="ao-add-role" className="font-medium text-heading">
              Role
            </label>
            <Select
              id="ao-add-role"
              value={role || roles.data?.default_role || ''}
              onValueChange={setRole}
              options={roleOptions(roles.data?.roles)}
            />
          </div>
          {add.error ? (
            <p className="m-0 text-[14px] text-destructive" role="alert">
              {errorMessage(add.error)}
            </p>
          ) : null}
        </div>
        <DialogFooter>
          <Button variant="secondary" onClick={close}>
            Cancel
          </Button>
          <Button
            disabled={!user || add.isPending}
            onClick={async () => {
              const ok = await add
                .mutateAsync({
                  org: org.id,
                  user_id: user,
                  role: role || undefined,
                })
                .then(
                  () => true,
                  () => false,
                )
              if (ok) {
                toast.success('Added')
                close()
              }
            }}
          >
            Add
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

// --- members ---------------------------------------------------------------------------------------

function Members({ slug, org, onInvite, onAdd }: { slug: string; org: Org; onInvite: () => void; onAdd: () => void }) {
  const members = useAuthMembers(slug, org.id)
  const roles = useAuthRoles(slug)
  const update = useUpdateAuthMember(slug)
  const remove = useRemoveAuthMember(slug)
  const [q, setQ] = useState('')
  const [role, setRole] = useState('')
  const [removing, setRemoving] = useState<AuthMember | null>(null)
  const shown = (members.data ?? []).filter((m) => {
    const hay = `${m.user.name} ${m.user.email ?? ''} ${m.user.username ?? ''}`.toLowerCase()
    return (!q || hay.includes(q.toLowerCase())) && (!role || m.role === role)
  })
  return (
    <Card className="min-w-0 p-0">
      <div className="flex flex-wrap items-center gap-3 border-b border-divider px-4 py-3">
        <div className="relative min-w-[200px] flex-1">
          <SearchIcon className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-faint" aria-hidden="true" />
          <label htmlFor="ao-m-search" className="sr-only">
            Search members
          </label>
          <Input id="ao-m-search" type="search" className="pl-9" placeholder="Search members" value={q} onChange={(e) => setQ(e.target.value)} />
        </div>
        <Select
          aria-label="Role"
          className="w-[150px]"
          value={role}
          onValueChange={setRole}
          options={[{ value: '', label: 'All roles' }, ...roleOptions(roles.data?.roles)]}
        />
        <span className="flex-1" />
        <Button variant="secondary" onClick={onAdd}>
          <PlusIcon className="size-4" aria-hidden="true" />
          Add a user
        </Button>
        <Button onClick={onInvite}>
          <MailIcon className="size-4" aria-hidden="true" />
          Invite
        </Button>
      </div>
      {members.error ? (
        <CardContent>
          <p className="m-0 text-destructive">{errorMessage(members.error)}</p>
        </CardContent>
      ) : members.isPending ? (
        <div className="flex flex-col gap-2 p-4" aria-label="Loading">
          {[0, 1, 2].map((i) => (
            <div key={i} className="h-11 animate-pulse rounded-lg bg-active" />
          ))}
        </div>
      ) : shown.length === 0 ? (
        <CardContent>
          <p className="m-0 text-subtle">{q || role ? 'Nobody matches.' : 'No members yet. Invite people, or add someone who has an account.'}</p>
        </CardContent>
      ) : (
        <Table stackBelow={640}>
          <TableHeader>
            <TableRow>
              <TableHead>Member</TableHead>
              <TableHead>Other organizations</TableHead>
              <TableHead>Role</TableHead>
              <TableHead>Joined</TableHead>
              <TableHead>Last active</TableHead>
              <TableHead>
                <span className="sr-only">Actions</span>
              </TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {shown.map((m) => {
              const who = m.user.name || m.user.email || m.user.username || 'Someone'
              const how = m.user.id === org.created_by ? 'Creator' : joinedBy(m.joined_by)
              const others = m.other_orgs ?? []
              return (
                <TableRow key={m.user.id}>
                  <TableCell>
                    <div className="flex items-center gap-2.5">
                      <PersonChip name={who} className="size-7" />
                      <div className="flex min-w-0 flex-col">
                        <span className="flex items-center gap-2">
                          <span className="truncate font-medium text-ink">{who}</span>
                          {how === 'Creator' ? (
                            <Badge tone="brand">Creator</Badge>
                          ) : how ? (
                            <span className="text-[12px] text-faint">{how}</span>
                          ) : null}
                        </span>
                        <span className="truncate text-[12.5px] text-muted-foreground">{m.user.email ?? m.user.username}</span>
                      </div>
                    </div>
                  </TableCell>
                  <TableCell>
                    {others.length === 0 ? (
                      <span className="text-[13px] text-faint">Only this one</span>
                    ) : (
                      <span className="flex items-center gap-1.5">
                        <Badge tone="neutral" className="font-mono">
                          {others[0]}
                        </Badge>
                        {others.length > 1 ? <span className="text-[12px] text-faint">+{others.length - 1}</span> : null}
                      </span>
                    )}
                  </TableCell>
                  <TableCell>
                    <Select
                      aria-label={`${who}'s role`}
                      className="w-[140px]"
                      value={m.role}
                      onValueChange={(v) =>
                        void run(
                          `${who} is ${v} now`,
                          update.mutateAsync({
                            org: org.id,
                            user: m.user.id,
                            body: { role: v },
                          }),
                        )
                      }
                      options={roleOptions(roles.data?.roles)}
                    />
                  </TableCell>
                  <TableCell className="whitespace-nowrap text-subtle">{formatDate(m.created_at)}</TableCell>
                  <TableCell className="text-subtle">{m.last_sign_in_at ? formatWhen(m.last_sign_in_at) : 'Never'}</TableCell>
                  <TableCell data-actions className="text-right">
                    <DropdownMenu>
                      <DropdownMenuTrigger asChild>
                        <Button variant="ghost" size="icon" aria-label={`More for ${who}`}>
                          <EllipsisIcon className="size-4" aria-hidden="true" />
                        </Button>
                      </DropdownMenuTrigger>
                      <DropdownMenuContent align="end">
                        <DropdownMenuItem onSelect={() => void navigator.clipboard.writeText(m.user.id).then(() => toast.success('User ID copied'))}>
                          Copy user ID
                        </DropdownMenuItem>
                        <DropdownMenuSeparator />
                        <DropdownMenuItem className="text-destructive" onSelect={() => setRemoving(m)}>
                          Remove from {org.name}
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
      <div className="border-t border-divider px-4 py-2.5 text-[12.5px] text-faint">
        {shown.length} of {members.data?.length ?? 0} · a role change reaches their sessions at the next refresh
      </div>
      <ConfirmDialog
        open={!!removing}
        onOpenChange={(o) => (o ? null : setRemoving(null))}
        title={`Remove ${removing?.user.name || removing?.user.email || 'them'}?`}
        description={`They leave ${org.name} and it stops being active in their sessions. Their account stays.`}
        confirmLabel="Remove"
        onConfirm={async () => {
          if (removing)
            await remove.mutateAsync({
              org: org.id,
              user: removing.user.id,
            })
          setRemoving(null)
        }}
      />
    </Card>
  )
}

// --- invitations -----------------------------------------------------------------------------------

function inviteStatus(i: AuthOrgInvitation) {
  if (i.status === 'pending') {
    const d = daysUntil(i.expires_at)
    return d <= 0 ? <Badge tone="warning">Runs out today</Badge> : <Badge tone="info">{d === 1 ? '1 day left' : `${d} days left`}</Badge>
  }
  if (i.status === 'accepted') return <Badge tone="success">Accepted</Badge>
  if (i.status === 'expired') return <Badge tone="neutral">Expired</Badge>
  return <Badge tone="neutral">Revoked</Badge>
}

function Invitations({ slug, org, onInvite }: { slug: string; org: Org; onInvite: () => void }) {
  const [all, setAll] = useState(false)
  const invitations = useAuthInvitations(slug, org.id, all)
  const revoke = useRevokeAuthInvitation(slug)
  return (
    <Card className="min-w-0 p-0">
      <div className="flex flex-wrap items-center gap-3 border-b border-divider px-4 py-3">
        <ToggleGroup
          type="single"
          variant="segment"
          aria-label="Which invitations"
          value={all ? 'all' : 'pending'}
          onValueChange={(v) => v && setAll(v === 'all')}
        >
          <ToggleGroupItem value="pending">Pending</ToggleGroupItem>
          <ToggleGroupItem value="all">All</ToggleGroupItem>
        </ToggleGroup>
        <span className="flex-1" />
        <Button onClick={onInvite}>
          <MailIcon className="size-4" aria-hidden="true" />
          Invite
        </Button>
      </div>
      {invitations.isPending ? (
        <CardContent>
          <p className="m-0 text-muted-foreground">Loading…</p>
        </CardContent>
      ) : (invitations.data ?? []).length === 0 ? (
        <CardContent>
          <p className="m-0 text-subtle">{all ? 'No invitations yet.' : 'Nobody is waiting to join.'}</p>
        </CardContent>
      ) : (
        <Table stackBelow={720}>
          <TableHeader>
            <TableRow>
              <TableHead>Email</TableHead>
              <TableHead>Role</TableHead>
              <TableHead>Invited by</TableHead>
              <TableHead>Sent</TableHead>
              <TableHead>Status</TableHead>
              <TableHead>
                <span className="sr-only">Actions</span>
              </TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {(invitations.data ?? []).map((i) => (
              <TableRow key={i.id}>
                <TableCell className="font-medium text-ink">{i.email}</TableCell>
                <TableCell>{i.role}</TableCell>
                <TableCell className="text-subtle">{i.invited_by === 'domain' ? 'Their domain' : i.invited_by}</TableCell>
                <TableCell className="whitespace-nowrap text-subtle">{formatDate(i.created_at)}</TableCell>
                <TableCell>{inviteStatus(i)}</TableCell>
                <TableCell data-actions className="text-right">
                  {i.status === 'pending' ? (
                    <Button
                      variant="ghost"
                      size="sm"
                      onClick={() =>
                        void run(
                          `The invitation to ${i.email} is revoked`,
                          revoke.mutateAsync({
                            org: org.id,
                            id: i.id,
                          }),
                        )
                      }
                    >
                      Revoke
                    </Button>
                  ) : null}
                </TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      )}
    </Card>
  )
}

// --- domains ---------------------------------------------------------------------------------------

function EnrollmentToggle({ slug, org, d }: { slug: string; org: Org; d: AuthOrgDomain }) {
  const update = useUpdateAuthDomain(slug)
  return (
    <ToggleGroup
      type="single"
      variant="segment"
      aria-label={`When someone signs in at ${d.domain}`}
      value={d.enrollment}
      onValueChange={(v) =>
        v && v !== d.enrollment
          ? void run(
              'Saved',
              update.mutateAsync({
                org: org.id,
                id: d.id,
                enrollment: v as AuthOrgDomain['enrollment'],
              }),
            )
          : undefined
      }
    >
      <ToggleGroupItem value="auto_invite">Invite them</ToggleGroupItem>
      <ToggleGroupItem value="manual">Nothing</ToggleGroupItem>
    </ToggleGroup>
  )
}

function Domains({ slug, org, defaultRole }: { slug: string; org: Org; defaultRole: string }) {
  const domains = useAuthDomains(slug, org.id)
  const add = useAddAuthDomain(slug)
  const update = useUpdateAuthDomain(slug)
  const del = useDeleteAuthDomain(slug)
  const [domain, setDomain] = useState('')
  const [verified, setVerified] = useState(true)
  return (
    <div className="flex flex-col gap-4">
      <Card>
        <CardHeader>
          <div className="flex flex-col gap-0.5">
            <CardTitle>Add a domain</CardTitle>
            <CardDescription>
              Its admins can prove it from your app with a code sent to an address there, or you can mark it verified. People who sign in with a
              confirmed email at a verified domain get an invitation as {defaultRole}.
            </CardDescription>
          </div>
        </CardHeader>
        <CardContent>
          <form
            className="flex flex-wrap items-center gap-3"
            onSubmit={async (e) => {
              e.preventDefault()
              const ok = await add
                .mutateAsync({
                  org: org.id,
                  domain: domain.trim(),
                  enrollment: 'auto_invite',
                  verified,
                })
                .then(
                  () => true,
                  (err: unknown) => {
                    toast.error('That didn’t work', errorMessage(err))
                    return false
                  },
                )
              if (ok) setDomain('')
            }}
          >
            <label htmlFor="ao-domain" className="sr-only">
              Domain
            </label>
            <Input
              id="ao-domain"
              className="max-w-[320px] font-mono"
              value={domain}
              onChange={(e) => setDomain(e.target.value)}
              placeholder="lahore.gov.pk"
            />
            <label className="flex items-center gap-2 text-[13.5px]">
              <Checkbox checked={verified} onCheckedChange={(v) => setVerified(v === true)} />I know it&apos;s theirs: mark it verified
            </label>
            <Button type="submit" variant="secondary" disabled={!domain.trim() || add.isPending}>
              <PlusIcon className="size-4" aria-hidden="true" />
              Add
            </Button>
          </form>
        </CardContent>
      </Card>
      <Card className="p-0">
        {(domains.data ?? []).length === 0 ? (
          <CardContent>
            <p className="m-0 text-subtle">{domains.isPending ? 'Loading…' : 'No domains yet.'}</p>
          </CardContent>
        ) : (
          (domains.data ?? []).map((d) => (
            <div key={d.id} className="flex flex-wrap items-center gap-3 border-divider px-4 py-3.5 [&:not(:last-child)]:border-b">
              <span className="flex size-8 items-center justify-center rounded-lg border border-border bg-active">
                <GlobeIcon className="size-4 text-ink" aria-hidden="true" />
              </span>
              <div className="flex min-w-[200px] flex-1 flex-col">
                <span className="font-mono text-[13.5px] text-ink">{d.domain}</span>
                <span className="text-[12.5px] text-faint">
                  {d.verified ? `Verified ${d.verified_at ? formatDate(d.verified_at) : ''}${verifiedBy(d.verified_by)}` : 'Not verified yet'}
                </span>
              </div>
              {d.verified ? <Badge tone="success">Verified</Badge> : null}
              <EnrollmentToggle slug={slug} org={org} d={d} />
              {!d.verified ? (
                <Button
                  variant="secondary"
                  size="sm"
                  onClick={() =>
                    void run(
                      `${d.domain} is verified`,
                      update.mutateAsync({
                        org: org.id,
                        id: d.id,
                        verified: true,
                      }),
                    )
                  }
                >
                  Mark verified
                </Button>
              ) : null}
              <Button
                variant="ghost"
                size="sm"
                onClick={() =>
                  void run(
                    `${d.domain} is removed`,
                    del.mutateAsync({
                      org: org.id,
                      id: d.id,
                    }),
                  )
                }
              >
                Remove
              </Button>
            </div>
          ))
        )}
      </Card>
    </div>
  )
}

// --- metadata and settings -------------------------------------------------------------------------

function JsonEditor({
  id,
  label,
  hint,
  value,
  onSave,
  pending,
}: {
  id: string
  label: string
  hint: string
  value: unknown
  onSave: (v: Record<string, unknown>) => void
  pending: boolean
}) {
  const initial = JSON.stringify(value ?? {}, null, 2)
  const [text, setText] = useState<string | null>(null)
  const current = text ?? initial
  let error: string | null = null
  try {
    const v = JSON.parse(current)
    if (!v || typeof v !== 'object' || Array.isArray(v)) error = 'Metadata is a JSON object, like {"plan": "city"}'
  } catch {
    error = 'That isn’t JSON yet'
  }
  return (
    <Card>
      <CardHeader>
        <div className="flex flex-col gap-0.5">
          <CardTitle id={`${id}-t`}>{label}</CardTitle>
          <CardDescription>{hint}</CardDescription>
        </div>
        {text !== null && text !== initial ? (
          <div className="flex gap-2">
            <Button variant="secondary" size="sm" onClick={() => setText(null)}>
              Discard
            </Button>
            <Button
              size="sm"
              disabled={!!error || pending}
              onClick={() => {
                onSave(JSON.parse(current) as Record<string, unknown>)
                setText(null)
              }}
            >
              Save
            </Button>
          </div>
        ) : null}
      </CardHeader>
      <CardContent className="flex flex-col gap-2">
        <Textarea
          id={id}
          aria-labelledby={`${id}-t`}
          className="min-h-[160px] font-mono text-[12.5px]"
          value={current}
          spellCheck={false}
          onChange={(e) => setText(e.target.value)}
        />
        {error && text !== null ? <p className="m-0 text-[13px] text-destructive">{error}</p> : null}
      </CardContent>
    </Card>
  )
}

function Metadata({ slug, org }: { slug: string; org: Org }) {
  const update = useUpdateAuthOrg(slug)
  return (
    <div className="grid gap-4 lg:grid-cols-2">
      <JsonEditor
        id="ao-public"
        label="Public metadata"
        hint="Your app reads it; only your backend and this console change it."
        value={org.public_metadata}
        pending={update.isPending}
        onSave={(v) =>
          void run(
            'Saved',
            update.mutateAsync({
              org: org.id,
              body: { public_metadata: v },
            }),
          )
        }
      />
      <JsonEditor
        id="ao-private"
        label="Private metadata"
        hint="Only your backend and this console see it: a plan, a billing id."
        value={org.private_metadata}
        pending={update.isPending}
        onSave={(v) =>
          void run(
            'Saved',
            update.mutateAsync({
              org: org.id,
              body: { private_metadata: v },
            }),
          )
        }
      />
    </div>
  )
}

function OrgSettingsForm({ slug, org, onDelete }: { slug: string; org: Org; onDelete: () => void }) {
  const update = useUpdateAuthOrg(slug)
  const navigate = useNavigate()
  const [name, setName] = useState(org.name)
  const [orgSlug, setOrgSlug] = useState(org.slug)
  const [image, setImage] = useState(org.image_url ?? '')
  const [max, setMax] = useState(org.max_members ? String(org.max_members) : '')
  const dirty =
    name !== org.name || orgSlug !== org.slug || image !== (org.image_url ?? '') || max !== (org.max_members ? String(org.max_members) : '')
  return (
    <div className="flex flex-col gap-4">
      <Card>
        <CardHeader>
          <CardTitle>Profile</CardTitle>
        </CardHeader>
        <CardContent>
          <form
            className="grid gap-3 md:grid-cols-2"
            onSubmit={async (e) => {
              e.preventDefault()
              const o = await update
                .mutateAsync({
                  org: org.id,
                  body: {
                    name: name.trim(),
                    slug: orgSlug.trim(),
                    image_url: image.trim() || null,
                    max_members: max.trim() ? Number(max) : null,
                  },
                })
                .catch((err: unknown) => {
                  toast.error('That didn’t work', errorMessage(err))
                  return null
                })
              if (!o) return
              toast.success('Saved')
              if (o.slug !== org.slug)
                navigate(paths.authOrg(slug, o), {
                  replace: true,
                })
            }}
          >
            <Field label="Name" htmlFor="ao-s-name">
              <Input id="ao-s-name" value={name} onChange={(e) => setName(e.target.value)} />
            </Field>
            <Field label="Slug" htmlFor="ao-s-slug" hint="Changing it changes the org claim in tokens at their next refresh">
              <Input id="ao-s-slug" className="font-mono" value={orgSlug} onChange={(e) => setOrgSlug(e.target.value)} />
            </Field>
            <Field label="Image" htmlFor="ao-s-image" hint="An https:// URL">
              <Input id="ao-s-image" value={image} onChange={(e) => setImage(e.target.value)} placeholder="https://…" />
            </Field>
            <Field label="Members at most" htmlFor="ao-s-max" hint="Empty: the project's limit">
              <Input id="ao-s-max" type="number" min={1} value={max} onChange={(e) => setMax(e.target.value)} placeholder="Unlimited" />
            </Field>
            <div className="flex justify-end gap-2 md:col-span-2">
              <Button
                variant="secondary"
                disabled={!dirty}
                onClick={() => {
                  setName(org.name)
                  setOrgSlug(org.slug)
                  setImage(org.image_url ?? '')
                  setMax(org.max_members ? String(org.max_members) : '')
                }}
              >
                Discard
              </Button>
              <Button type="submit" disabled={!dirty || update.isPending}>
                Save
              </Button>
            </div>
          </form>
        </CardContent>
      </Card>
      <Card>
        <CardContent className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex flex-col gap-0.5">
            <span className="font-medium text-heading">Delete {org.name}</span>
            <span className="text-[13px] text-muted-foreground">Its memberships, invitations and domains go. People&apos;s accounts stay.</span>
          </div>
          <Button variant="danger-outline" onClick={onDelete}>
            Delete
          </Button>
        </CardContent>
      </Card>
    </div>
  )
}

// --- the right rail --------------------------------------------------------------------------------

/** How a domain was verified: "email:x@y" is a code sent there, "operator:name" is a person in the console. */
function verifiedBy(v?: string | null) {
  if (!v) return ''
  if (v.startsWith('email:')) return ` with a code sent to ${v.slice(6)}`
  if (v.startsWith('operator:')) return ` in the console by ${v.slice(9)}`
  return ` by ${v}`
}

/** The right rail. It leaves out the panel for the tab that's open, which already shows it in full. */
function Rail({ slug, org, defaultRole, tab }: { slug: string; org: Org; defaultRole: string; tab: string }) {
  const domains = useAuthDomains(slug, org.id)
  const invitations = useAuthInvitations(slug, org.id)
  const d = domains.data?.find((x) => x.verified) ?? domains.data?.[0]
  const pending = invitations.data ?? []
  return (
    <div className="flex flex-[1_1_300px] flex-col gap-4">
      {tab !== 'domains' ? (
        <Card>
          <CardHeader>
            <CardTitle>{d?.verified ? 'Verified domain' : 'Domain'}</CardTitle>
          </CardHeader>
          <CardContent className="flex flex-col gap-3">
            {d ? (
              <>
                <div className="flex items-center gap-2.5">
                  <span className="flex size-8 items-center justify-center rounded-lg border border-border bg-active">
                    <GlobeIcon className="size-4 text-ink" aria-hidden="true" />
                  </span>
                  <span className="flex min-w-0 flex-1 flex-col">
                    <span className="truncate font-mono text-[13px] text-ink">{d.domain}</span>
                    <span className="text-[12px] text-faint">
                      {d.verified && d.verified_at ? `Verified ${formatDate(d.verified_at)}` : 'Not verified yet'}
                    </span>
                  </span>
                  {d.verified ? <Badge tone="success">Verified</Badge> : null}
                </div>
                <span className="text-[12.5px] text-muted-foreground">When someone signs in with this domain</span>
                <EnrollmentToggle slug={slug} org={org} d={d} />
                <span className="text-[12px] text-faint">
                  {d.enrollment === 'auto_invite' ? `They get an invitation as ${defaultRole}, the default role.` : 'They join only by invitation.'}
                </span>
              </>
            ) : (
              <p className="m-0 text-[13px] text-subtle">No domain. Add one so people at it are invited.</p>
            )}
          </CardContent>
        </Card>
      ) : null}
      {tab !== 'invitations' ? (
        <Card>
          <CardHeader>
            <CardTitle>Pending invitations</CardTitle>
            <span className="text-[12.5px] text-faint">{pending.length}</span>
          </CardHeader>
          <CardContent className="flex flex-col py-1">
            {pending.length === 0 ? (
              <p className="m-0 py-3 text-[13px] text-subtle">Nobody is waiting to join.</p>
            ) : (
              pending.slice(0, 4).map((i) => {
                const days = daysUntil(i.expires_at)
                return (
                  <div key={i.id} className="flex items-center justify-between gap-3 border-divider py-2.5 [&:not(:last-child)]:border-b">
                    <span className="flex min-w-0 flex-col">
                      <span className="truncate text-[13.5px] text-ink">{i.email}</span>
                      <span className="truncate text-[12px] text-faint">
                        {i.role} · by {i.invited_by === 'domain' ? 'their domain' : i.invited_by}
                      </span>
                    </span>
                    <span className={cn('shrink-0 text-[12px]', days <= 0 ? 'text-warning' : 'text-subtle')}>
                      {days <= 0 ? 'Runs out today' : `${days} ${days === 1 ? 'day' : 'days'} left`}
                    </span>
                  </div>
                )
              })
            )}
          </CardContent>
        </Card>
      ) : null}
      {tab !== 'metadata' ? (
        <Card>
          <CardHeader>
            <div className="flex flex-col gap-0.5">
              <CardTitle>Public metadata</CardTitle>
              <CardDescription>The app reads it; only your backend and the console change it.</CardDescription>
            </div>
          </CardHeader>
          <CardContent>
            <JsonBlock value={org.public_metadata ?? {}} />
          </CardContent>
        </Card>
      ) : null}
    </div>
  )
}

/** Auth › Organizations › one of them: its members, invitations, domains and settings. */
export function AuthOrg() {
  const { project, loading } = useScopedProject()
  const slug = project?.slug ?? ''
  const { org: param = '' } = useParams()
  const org = useAuthOrg(slug, param)
  const settings = useAuthSettings(slug)
  const members = useAuthMembers(slug, org.data?.id ?? '')
  const invitations = useAuthInvitations(slug, org.data?.id ?? '')
  const domains = useAuthDomains(slug, org.data?.id ?? '')
  const del = useDeleteAuthOrg(slug)
  const navigate = useNavigate()
  const [tab, setTab] = useState('members')
  const [inviting, setInviting] = useState(false)
  const [adding, setAdding] = useState(false)
  const [deleting, setDeleting] = useState(false)
  const creator = useMemo(() => members.data?.find((m) => m.user.id === org.data?.created_by), [members.data, org.data])
  if (loading || !project) return <PageSkeleton />
  const noun = nounOf(settings.data?.orgs)
  const defaultRole = settings.data?.orgs.default_role ?? 'member'
  const crumb = (
    <div className="text-[14px] text-muted-foreground">
      <Link to={paths.authOrgs(slug)} className="text-subtle no-underline">
        {noun.Many}
      </Link>{' '}
      / {org.data?.name ?? param}
    </div>
  )
  if (org.error || !org.data) {
    return (
      <DetailState
        crumb={crumb}
        error={org.error}
        what={noun.one}
        back={{
          to: paths.authOrgs(slug),
          label: `Back to ${noun.many}`,
        }}
      />
    )
  }
  const o = org.data
  const counts = {
    members: members.data?.length ?? o.members,
    invitations: invitations.data?.length,
    domains: domains.data?.length,
  }

  return (
    <>
      {crumb}
      <div className="flex flex-wrap items-start justify-between gap-4">
        <div className="flex items-center gap-3.5">
          <OrgAvatar name={o.name} slug={o.slug} image={o.image_url} size={44} />
          <div className="flex flex-col gap-1">
            <div className="flex flex-wrap items-center gap-2.5">
              <h1 className="m-0 text-[24px] font-semibold tracking-[-0.022em] text-heading">{o.name}</h1>
              <Badge tone="neutral" className="font-mono">
                {o.slug}
              </Badge>
            </div>
            <span className="text-[13.5px] text-muted-foreground">
              {o.members} {o.members === 1 ? 'member' : 'members'} · made {formatDate(o.created_at)}
              {creator ? ` by ${creator.user.name || creator.user.email}` : ''} · <span className="font-mono text-[12.5px] text-faint">{o.id}</span>
            </span>
          </div>
        </div>
        <div className="flex gap-2">
          <Button variant="secondary" onClick={() => void navigator.clipboard.writeText(o.id).then(() => toast.success('ID copied'))}>
            <CopyIcon className="size-4" aria-hidden="true" />
            Copy ID
          </Button>
          <Button variant="danger-outline" onClick={() => setDeleting(true)}>
            Delete {noun.one}
          </Button>
        </div>
      </div>

      <Tabs value={tab} onValueChange={(v) => setTab(String(v))} className="gap-4">
        <TabsList aria-label={`${o.name}'s pages`}>
          <TabsTrigger value="members">
            Members <span className="text-muted-foreground">{counts.members}</span>
          </TabsTrigger>
          <TabsTrigger value="invitations">
            Invitations {counts.invitations !== undefined ? <span className="text-muted-foreground">{counts.invitations}</span> : null}
          </TabsTrigger>
          <TabsTrigger value="domains">
            Domains {counts.domains !== undefined ? <span className="text-muted-foreground">{counts.domains}</span> : null}
          </TabsTrigger>
          <TabsTrigger value="metadata">Metadata</TabsTrigger>
          <TabsTrigger value="settings">Settings</TabsTrigger>
        </TabsList>
        <div className="flex flex-wrap items-start gap-4">
          <div className="min-w-0 flex-[999_1_560px]">
            <TabsContent value="members">
              <Members slug={slug} org={o} onInvite={() => setInviting(true)} onAdd={() => setAdding(true)} />
            </TabsContent>
            <TabsContent value="invitations">
              <Invitations slug={slug} org={o} onInvite={() => setInviting(true)} />
            </TabsContent>
            <TabsContent value="domains">
              <Domains slug={slug} org={o} defaultRole={defaultRole} />
            </TabsContent>
            <TabsContent value="metadata">
              <Metadata slug={slug} org={o} />
            </TabsContent>
            <TabsContent value="settings">
              <OrgSettingsForm key={`${o.id}:${o.slug}:${o.name}`} slug={slug} org={o} onDelete={() => setDeleting(true)} />
            </TabsContent>
          </div>
          <Rail slug={slug} org={o} defaultRole={defaultRole} tab={tab} />
        </div>
      </Tabs>

      <InviteDialog slug={slug} org={o} open={inviting} onOpenChange={setInviting} />
      <AddUserDialog slug={slug} org={o} members={members.data ?? []} open={adding} onOpenChange={setAdding} />
      <ConfirmDialog
        open={deleting}
        onOpenChange={setDeleting}
        title={`Delete ${o.name}?`}
        description={`Its ${o.members} memberships, invitations and domains go, and it leaves everyone's sessions. People's accounts stay.`}
        confirmLabel="Delete"
        typeToConfirm={o.slug}
        onConfirm={async () => {
          await del.mutateAsync(o.id)
          setDeleting(false)
          navigate(paths.authOrgs(slug))
        }}
      />
    </>
  )
}
