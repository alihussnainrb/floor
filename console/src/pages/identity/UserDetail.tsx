import { useState } from 'react'
import { useDocumentTitle } from '@/lib/media'
import { Link, useNavigate, useParams } from 'react-router'

import { useConfirm } from '@/components/Confirm'
import { DetailState } from '@/components/layout/DetailState'
import { SaveState } from '@/components/SaveState'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { toast } from '@/components/ui/toast'
import { useUnsavedChanges } from '@/lib/unsaved'
import { ConfirmDialog } from '@/components/ConfirmDialog'
import { LinkResult } from '@/components/identity/LinkResult'
import { ProjectAvatar } from '@/components/ProjectAvatar'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import {
  Dialog,
  DialogContent,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { Select } from '@/components/ui/select'
import { Switch } from '@/components/ui/switch'
import { errorMessage, type Link as LinkT, type User, type UserEvent } from '@/lib/api'
import { paths } from '@/lib/paths'
import {
  useAllRoleDefs,
  useDeleteUser,
  useEvents,
  useIssueLink,
  useMe,
  useOrgs,
  useRevokeSessions,
  useSessions,
  useSetUserRoles,
  useUpdateUser,
  useUser,
} from '@/lib/queries'
import { formatDate, formatWhen, initials } from '@/lib/utils'

function describeEvent(e: UserEvent) {
  const by = e.actor && e.actor !== 'the user' ? ` · by ${e.actor}` : ''
  switch (e.kind) {
    case 'created':
      return `Account created (${e.detail})${by}`
    case 'invited':
      return `Invited (${e.detail})${by}`
    case 'invite_accepted':
      return 'Accepted the invite and set a password'
    case 'invite_resent':
      return `New invite link created${by}`
    case 'reset_link_created':
      return `Password-reset link created${by}`
    case 'signed_in':
      return `Signed in to ${e.detail}`
    case 'password_set':
      return `Password set: ${e.detail}${by}`
    case 'roles_changed':
      return `Project roles changed: ${e.detail}${by}`
    case 'operator_changed':
      return `Platform operator access ${e.detail}${by}`
    case 'disabled':
      return `Account disabled${by}`
    case 'active':
      return `Account enabled${by}`
    case 'signed_out_everywhere':
      return `Signed out everywhere (${e.detail})${by}`
    default:
      return `${e.kind}${e.detail ? `: ${e.detail}` : ''}${by}`
  }
}

/** `Chrome on Windows`, `floor CLI`, … from a user-agent string. */
function describeAgent(ua: string | null) {
  if (!ua) return 'Unknown device'
  if (ua.startsWith('floor-cli')) return 'floor CLI'
  const browser = /Edg\//.test(ua)
    ? 'Edge'
    : /Firefox\//.test(ua)
      ? 'Firefox'
      : /Chrome\//.test(ua)
        ? 'Chrome'
        : /Safari\//.test(ua)
          ? 'Safari'
          : 'Browser'
  const os = /Windows/.test(ua)
    ? 'Windows'
    : /Android/.test(ua)
      ? 'Android'
      : /iPhone|iPad/.test(ua)
        ? 'iOS'
        : /Mac OS/.test(ua)
          ? 'macOS'
          : /Linux/.test(ua)
            ? 'Linux'
            : ''
  return os ? `${browser} on ${os}` : browser
}

function StatusBadge({ user }: { user: User }) {
  if (user.status === 'disabled') return <Badge tone="neutral">Disabled</Badge>
  if (user.status === 'invited') return <Badge tone="info">Invited</Badge>
  return <Badge tone="success">Active</Badge>
}

function RolesCard({ user }: { user: User }) {
  const { projects, roleDefs } = useAllRoleDefs()
  const setRoles = useSetUserRoles(user.id)
  const current = Object.fromEntries(user.roles.map((r) => [r.project, r.role]))
  const [draft, setDraft] = useState<Record<string, string> | null>(null)
  const roles = draft ?? current
  useUnsavedChanges(!!draft, 'Role changes')

  async function save() {
    if (!draft) return
    const list = Object.entries(draft)
      .filter(([, role]) => role)
      .map(([project, role]) => ({ project, role }))
    const ok = await setRoles
      .mutateAsync(list)
      .then(() => true)
      .catch(() => false)
    if (ok) setDraft(null)
  }

  return (
    <Card aria-labelledby="ud-roles">
      <CardHeader className="flex-wrap">
        <div>
          <CardTitle id="ud-roles">Project roles</CardTitle>
          <p className="m-0 mt-0.5 text-[14px] text-muted-foreground">
            Floor signs these into their token; each product decides what the role can do.
          </p>
        </div>
        {draft ? (
          <div className="flex gap-2">
            <Button variant="secondary" size="sm" onClick={() => setDraft(null)}>
              Discard
            </Button>
            <Button size="sm" onClick={save} disabled={setRoles.isPending}>
              {setRoles.isPending ? 'Saving…' : 'Save roles'}
            </Button>
          </div>
        ) : null}
      </CardHeader>
      <CardContent className="flex flex-col gap-3">
        {projects.length === 0 ? (
          <p className="m-0 text-[14px] text-subtle">No projects yet.</p>
        ) : (
          <Table stackBelow={520} className="text-[14px]">
            <TableHeader>
              <TableRow>
                <TableHead>Project</TableHead>
                <TableHead>Role</TableHead>
                <TableHead>What it can do</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {projects.map((p) => {
                const defs = roleDefs[p.slug] ?? []
                const role = roles[p.slug] ?? ''
                const desc = defs.find((d) => d.role === role)?.description
                return (
                  <TableRow key={p.slug}>
                    <TableCell>
                      <div className="flex items-center gap-2.5">
                        <ProjectAvatar slug={p.slug} size="sm" />
                        <Link
                          to={paths.access(p.slug)}
                          className={
                            role
                              ? 'font-medium text-heading no-underline hover:text-primary'
                              : 'font-medium text-subtle no-underline hover:text-primary'
                          }
                        >
                          {p.name}
                        </Link>
                      </div>
                    </TableCell>
                    <TableCell>
                      <label htmlFor={`ud-role-${p.slug}`} className="sr-only">
                        Role in {p.name}
                      </label>
                      <Select
                        id={`ud-role-${p.slug}`}
                        value={role}
                        onValueChange={(v) => {
                          setDraft({ ...roles, [p.slug]: v })
                          setRoles.reset()
                        }}
                        disabled={defs.length === 0}
                        className="min-w-40"
                        options={[
                          { value: '', label: defs.length ? 'No access' : 'No roles defined' },
                          ...defs.map((d) => ({ value: d.role, label: d.role })),
                        ]}
                      />
                    </TableCell>
                    <TableCell className="text-subtle">{role ? desc || '—' : ''}</TableCell>
                  </TableRow>
                )
              })}
            </TableBody>
          </Table>
        )}
        <p className="m-0 text-[14px] text-muted-foreground">
          Each project sets up its roles on its access page. Open a project's name to go there.
        </p>
        {setRoles.error ? (
          <p className="m-0 text-[14px] text-destructive" role="alert">
            {errorMessage(setRoles.error)}
          </p>
        ) : null}
      </CardContent>
    </Card>
  )
}

function ProfileCard({ user, isSelf }: { user: User; isSelf: boolean }) {
  const orgs = useOrgs()
  const update = useUpdateUser(user.id)
  const access = useUpdateUser(user.id)
  const confirm = useConfirm()
  return (
    <Card aria-labelledby="ud-profile">
      <CardHeader>
        <CardTitle id="ud-profile">Profile</CardTitle>
      </CardHeader>
      <CardContent className="flex flex-col gap-3">
        <dl className="m-0 grid grid-cols-[110px_1fr] items-center gap-x-3 gap-y-2.5 text-[14px]">
          <dt className="text-muted-foreground">Organization</dt>
          {/* The organization saves as soon as it is picked: the assistant asks first. */}
          <dd className="m-0" data-agent-confirm={`Moves ${user.name} to another organization`}>
            <label htmlFor="ud-org" className="sr-only">
              Organization
            </label>
            <Select
              id="ud-org"
              value={user.org?.slug ?? ''}
              onValueChange={(v) => update.mutate({ org: v || null })}
              className="w-full"
              options={[
                { value: '', label: 'None' },
                ...(orgs.data ?? []).map((o) => ({ value: o.slug, label: o.name })),
              ]}
            />
            <div className="mt-1 min-h-5">
              <SaveState m={update} />
            </div>
          </dd>
          <dt className="text-muted-foreground">Console access</dt>
          <dd className="m-0 flex items-center gap-2.5">
            <Switch
              checked={user.operator}
              onCheckedChange={(operator) =>
                void confirm(
                  operator
                    ? {
                        title: `Make ${user.name} an operator?`,
                        description: 'Operators can use the whole console: every project, device and secret.',
                        confirmLabel: 'Make operator',
                        onConfirm: () => access.mutateAsync({ operator }),
                      }
                    : {
                        title: `Remove console access for ${user.name}?`,
                        description: 'Their console sessions and access tokens stop working at once. Product sign-in is unchanged.',
                        confirmLabel: 'Remove access',
                        onConfirm: () => access.mutateAsync({ operator }),
                      },
                )
              }
              disabled={isSelf || access.isPending}
              aria-label="Platform operator"
            />
            <span>{user.operator ? 'Platform operator' : 'None'}</span>
            <SaveState m={access} />
          </dd>
          <dt className="text-muted-foreground">Sign-in</dt>
          <dd className="m-0">{user.has_password ? 'Password' : 'No password yet'}</dd>
          <dt className="text-muted-foreground">User ID</dt>
          <dd className="m-0 font-mono break-all">{user.id}</dd>
          <dt className="text-muted-foreground">Created</dt>
          <dd className="m-0">{formatDate(user.created_at)}</dd>
          <dt className="text-muted-foreground">Last sign-in</dt>
          <dd className="m-0">
            {user.last_sign_in_at ? formatWhen(user.last_sign_in_at) : 'Never'}
          </dd>
        </dl>
        {isSelf ? (
          <p className="m-0 text-[14px] text-muted-foreground">
            You can't remove your own operator access.
          </p>
        ) : null}
      </CardContent>
    </Card>
  )
}

function SessionsCard({ user }: { user: User }) {
  const sessions = useSessions(user.id)
  const revoke = useRevokeSessions(user.id)
  const [confirming, setConfirming] = useState(false)
  const list = sessions.data ?? []
  return (
    <Card aria-labelledby="ud-sessions">
      <CardHeader>
        <CardTitle id="ud-sessions">Sessions</CardTitle>
        {list.length > 0 ? (
          <button
            type="button"
            onClick={() => setConfirming(true)}
            className="cursor-pointer rounded-sm px-2 py-1 text-[14px] font-medium text-destructive hover:bg-destructive-bg"
          >
            Sign out all
          </button>
        ) : null}
      </CardHeader>
      <CardContent className="flex flex-col gap-2.5">
        {sessions.isPending ? (
          <p className="m-0 text-[14px] text-muted-foreground">Loading…</p>
        ) : sessions.error ? (
          <p className="m-0 text-[14px] text-destructive" role="alert">
            {errorMessage(sessions.error)}
          </p>
        ) : list.length === 0 ? (
          <p className="m-0 text-[14px] text-subtle">No active sessions.</p>
        ) : (
          list.map((s) => (
            <div key={s.id} className="rounded-lg border border-divider px-3 py-2.5 text-[14px]">
              <div className="font-medium text-heading">{describeAgent(s.user_agent)}</div>
              <div className="text-muted-foreground">
                {s.kind === 'sso' ? 'Product sign-in' : 'Floor console'} · last active{' '}
                {formatWhen(s.last_seen_at)} · ends{' '}
                {formatDate(s.expires_at)}
              </div>
            </div>
          ))
        )}
      </CardContent>
      <ConfirmDialog
        open={confirming}
        onOpenChange={setConfirming}
        title={`Sign ${user.name} out everywhere?`}
        description="Every console and product session for this account ends now, including refresh tokens. They can sign in again with their password."
        confirmLabel="Sign out all"
        onConfirm={() => revoke.mutateAsync(undefined)}
      />
    </Card>
  )
}

function ActivityCard({ user }: { user: User }) {
  const events = useEvents(user.id)
  return (
    <Card aria-labelledby="ud-events">
      <CardHeader>
        <CardTitle id="ud-events">Recent account activity</CardTitle>
      </CardHeader>
      <CardContent>
        {events.isPending ? (
          <p className="m-0 text-[14px] text-muted-foreground">Loading…</p>
        ) : events.error ? (
          <p className="m-0 text-[14px] text-destructive" role="alert">
            {errorMessage(events.error)}
          </p>
        ) : events.data.length === 0 ? (
          <p className="m-0 text-[14px] text-subtle">Nothing yet.</p>
        ) : (
          <ol className="m-0 list-none p-0 text-[14px]">
            {(events.data ?? []).map((e, i) => (
              <li
                key={`${e.at}-${i}`}
                className="grid grid-cols-[120px_1fr] gap-3 border-b border-divider py-2 last:border-b-0"
              >
                <span className="text-muted-foreground">{formatWhen(e.at)}</span>
                <span>{describeEvent(e)}</span>
              </li>
            ))}
          </ol>
        )}
      </CardContent>
    </Card>
  )
}

export function UserDetail() {
  const { id = '' } = useParams()
  const navigate = useNavigate()
  const user = useUser(id)
  useDocumentTitle(user.data?.name ?? 'User')
  const me = useMe()
  const update = useUpdateUser(id)
  const issueLink = useIssueLink(id)
  const del = useDeleteUser()
  const [link, setLink] = useState<LinkT | null>(null)
  const [disabling, setDisabling] = useState(false)
  const [deleting, setDeleting] = useState(false)

  if (user.isPending || user.error) {
    return <DetailState error={user.error} what="user" back={{ to: paths.people, label: 'Back to people' }} />
  }

  const u = user.data
  const isSelf = me.data?.kind === 'user' && me.data.user.id === u.id

  async function makeLink() {
    const l = await issueLink.mutateAsync(undefined).catch(() => null)
    if (l) setLink(l)
  }

  return (
    <>
      <div className="text-[14px] text-muted-foreground">
        <Link to={paths.people} className="text-subtle no-underline hover:text-primary">
          People
        </Link>{' '}
        / {u.name}
      </div>
      <div className="-mt-2 flex flex-wrap items-center justify-between gap-4">
        <div className="flex items-center gap-3.5">
          <span className="flex size-[52px] items-center justify-center rounded-full bg-accent text-lg font-medium text-accent-foreground">
            {initials(u.name)}
          </span>
          <div>
            <h1 className="m-0 text-[28px] font-medium tracking-[-0.01em]">{u.name}</h1>
            <div className="flex flex-wrap items-center gap-2 text-subtle">
              {u.email}
              {u.org ? ` · ${u.org.name}` : ''}
              <StatusBadge user={u} />
            </div>
          </div>
        </div>
        <div className="flex flex-wrap gap-2.5">
          {u.status !== 'disabled' ? (
            <Button variant="secondary" onClick={makeLink} disabled={issueLink.isPending}>
              {u.status === 'invited' ? 'New invite link' : 'Password-reset link'}
            </Button>
          ) : null}
          {u.status === 'disabled' ? (
            <Button
              variant="secondary"
              onClick={() =>
                update.mutate({ status: 'active' }, { onSuccess: () => toast.success(`${u.name} can sign in again`) })
              }
              disabled={update.isPending}
            >
              {update.isPending ? 'Enabling…' : 'Enable user'}
            </Button>
          ) : u.status === 'active' && !isSelf ? (
            <Button variant="danger-outline" onClick={() => setDisabling(true)}>
              Disable user
            </Button>
          ) : null}
        </div>
      </div>
      {issueLink.error || update.error ? (
        <p className="m-0 text-[14px] text-destructive" role="alert">
          {errorMessage(issueLink.error ?? update.error)}
        </p>
      ) : null}

      <div className="flex flex-wrap items-start gap-4">
        <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-4">
          <RolesCard key={u.roles.map((r) => `${r.project}:${r.role}`).join(',')} user={u} />
          <ActivityCard user={u} />
        </div>
        <aside className="flex flex-[1_1_300px] flex-col gap-4">
          <ProfileCard user={u} isSelf={isSelf} />
          <SessionsCard user={u} />
          {!isSelf ? (
            <Card className="border-destructive-border px-5 py-[18px]">
              <h2 className="m-0 text-base font-medium">Delete account</h2>
              <p className="m-0 mt-0.5 mb-3 text-[14px] text-subtle">
                Removes the account, its roles and sessions. Disable instead if they might come
                back.
              </p>
              <Button variant="danger-outline" size="sm" onClick={() => setDeleting(true)}>
                Delete account
              </Button>
            </Card>
          ) : null}
        </aside>
      </div>

      <Dialog open={link !== null} onOpenChange={(o) => !o && setLink(null)}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>{link?.kind === 'invite' ? 'New invite link' : 'Password-reset link'}</DialogTitle>
          </DialogHeader>
          {link ? <LinkResult link={link} email={u.email} /> : null}
          <DialogFooter>
            <Button onClick={() => setLink(null)}>Done</Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
      <ConfirmDialog
        open={disabling}
        onOpenChange={setDisabling}
        title={`Disable ${u.name}?`}
        description="They're signed out everywhere and can't sign in until you enable the account again. Their roles are kept."
        confirmLabel="Disable user"
        onConfirm={() => update.mutateAsync({ status: 'disabled' })}
      />
      <ConfirmDialog
        open={deleting}
        onOpenChange={setDeleting}
        title={`Delete ${u.name}?`}
        description="The account, its project roles and sessions are deleted. This can't be undone."
        confirmLabel="Delete account"
        typeToConfirm={u.email}
        onConfirm={async () => {
          await del.mutateAsync(u.id)
          navigate(paths.people, { replace: true })
        }}
      />
    </>
  )
}
