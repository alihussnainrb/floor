import { useState } from 'react'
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
import { BanIcon, KeyRoundIcon, LogOutIcon, Trash2Icon } from 'lucide-react'
import { Fact, Panel, PageWithRail, Rail, RailSection, Stat, Stats, TeamTile } from '@/components/admin/parts'
import { PageHeader } from '@/components/layout/PageHeader'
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
import { usePaneCrumb } from '@/lib/crumb'
import { paths } from '@/lib/paths'
import {
  useAdminSummary,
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
import { formatAgo, formatDate, formatWhen } from '@/lib/utils'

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
  if (user.status === 'disabled') return <Badge tone="neutral">Suspended</Badge>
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
                              ? 'font-medium text-heading no-underline hover:text-brand'
                              : 'font-medium text-subtle no-underline hover:text-brand'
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

/** The rail's account facts, and the two switches a super admin may flip: team and super admin. */
function AccountRail({ user, isSelf, onDelete }: { user: User; isSelf: boolean; onDelete: () => void }) {
  const orgs = useOrgs()
  const update = useUpdateUser(user.id)
  const access = useUpdateUser(user.id)
  const confirm = useConfirm()
  return (
    <Rail label="Account">
      <RailSection title="Account">
        <Fact label="Sign-in">
          {[user.passkeys ? `${user.passkeys} ${user.passkeys === 1 ? 'passkey' : 'passkeys'}` : null, user.has_password ? 'Password' : null, user.github ? `GitHub ${user.github}` : null]
            .filter(Boolean)
            .join(' · ') || 'No way in yet'}
        </Fact>
        <Fact label="Joined">{formatDate(user.created_at)}</Fact>
        <Fact label="User ID" mono>
          <span className="break-all">{user.id}</span>
        </Fact>
      </RailSection>
      <RailSection title="Team">
        {/* The team saves as soon as it is picked: the assistant asks first. */}
        <div data-agent-confirm={`Moves ${user.name} to another team`} className="flex flex-col gap-1">
          <label htmlFor="ud-org" className="sr-only">
            Team
          </label>
          <Select
            id="ud-org"
            value={user.org?.slug ?? ''}
            onValueChange={(v) => update.mutate({ org: v || null })}
            className="w-full"
            options={[{ value: '', label: 'No team' }, ...(orgs.data ?? []).map((o) => ({ value: o.slug, label: o.name }))]}
          />
          <SaveState m={update} />
        </div>
      </RailSection>
      <RailSection title="Super admin">
        <div className="flex items-center gap-2.5">
          <Switch
            checked={user.operator}
            onCheckedChange={(operator) =>
              void confirm(
                operator
                  ? {
                      title: `Make ${user.name} a super admin?`,
                      description: 'Super admins run Floor itself: every team, the server, sign-ups and billing.',
                      confirmLabel: 'Make super admin',
                      onConfirm: () => access.mutateAsync({ operator }),
                    }
                  : {
                      title: `Remove super admin from ${user.name}?`,
                      description: 'Their admin panel sessions and access tokens stop working at once. Their own team is unchanged.',
                      confirmLabel: 'Remove',
                      onConfirm: () => access.mutateAsync({ operator }),
                    },
              )
            }
            disabled={isSelf || access.isPending}
            aria-label="Super admin"
          />
          <span>{user.operator ? 'Super admin' : 'No'}</span>
          <SaveState m={access} />
        </div>
        {isSelf ? <p className="m-0 text-[13px] text-muted-foreground">You can't remove your own.</p> : null}
      </RailSection>
      {user.org ? (
        <RailSection title="Support">
          <p className="m-0 text-[13px] text-muted-foreground">You can't open {user.org.name}'s projects from here. Its owners decide who outside the team sees them.</p>
        </RailSection>
      ) : null}
      {!isSelf ? (
        <RailSection title="Delete">
          <p className="m-0 text-[13px] text-muted-foreground">Only if they ask. Suspend instead if they might come back.</p>
          <Button variant="danger-outline" className="w-full" onClick={onDelete}>
            <Trash2Icon aria-hidden="true" />
            Delete account
          </Button>
        </RailSection>
      ) : null}
    </Rail>
  )
}

/** Their sessions now, and their sign-ins from the account's events. */
function SignInsPanel({ user }: { user: User }) {
  const sessions = useSessions(user.id)
  const events = useEvents(user.id)
  const signIns = (events.data ?? []).filter((e) => e.kind === 'signed_in').slice(0, 10)
  const list = sessions.data ?? []
  return (
    <>
      <Panel id="ud-sessions" title="Signed in now" sub={list.length ? `${list.length} ${list.length === 1 ? 'session' : 'sessions'}` : undefined}>
        {sessions.isPending ? (
          <p className="m-0 px-4 py-4 text-muted-foreground">Loading…</p>
        ) : list.length === 0 ? (
          <p className="m-0 px-4 py-4 text-muted-foreground">Not signed in anywhere.</p>
        ) : (
          <Table stackBelow={520}>
            <TableHeader>
              <TableRow>
                <TableHead>Device</TableHead>
                <TableHead>Into</TableHead>
                <TableHead>Last active</TableHead>
                <TableHead>Ends</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {list.map((s) => (
                <TableRow key={s.id}>
                  <TableCell className="text-heading">{describeAgent(s.user_agent)}</TableCell>
                  <TableCell>{s.kind === 'sso' ? 'A product' : 'Floor console'}</TableCell>
                  <TableCell className="text-muted-foreground">{formatAgo(s.last_seen_at)}</TableCell>
                  <TableCell className="text-muted-foreground">{formatDate(s.expires_at)}</TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        )}
      </Panel>
      <Panel id="ud-signins" title="Sign-ins" sub="The latest ten from the account's history.">
        {signIns.length === 0 ? (
          <p className="m-0 px-4 py-4 text-muted-foreground">{events.isPending ? 'Loading…' : 'None yet.'}</p>
        ) : (
          <Table stackBelow={420}>
            <TableHeader>
              <TableRow>
                <TableHead>When</TableHead>
                <TableHead>Into</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {signIns.map((e, i) => (
                <TableRow key={`${e.at}-${i}`}>
                  <TableCell className="whitespace-nowrap text-muted-foreground">{formatWhen(e.at)}</TableCell>
                  <TableCell>{e.detail}</TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        )}
      </Panel>
    </>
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
  usePaneCrumb(user.data?.name)
  const me = useMe()
  const summary = useAdminSummary(true)
  const sessions = useSessions(id)
  const update = useUpdateUser(id)
  const issueLink = useIssueLink(id)
  const revoke = useRevokeSessions(id)
  const del = useDeleteUser()
  const [link, setLink] = useState<LinkT | null>(null)
  const [disabling, setDisabling] = useState(false)
  const [signingOut, setSigningOut] = useState(false)
  const [deleting, setDeleting] = useState(false)

  if (user.isPending || user.error) {
    return <DetailState error={user.error} what="person" back={{ to: paths.people, label: 'Back to people' }} />
  }

  const u = user.data
  const isSelf = me.data?.kind === 'user' && me.data.user.id === u.id
  const team = u.org ? summary.data?.teams.find((t) => t.slug === u.org?.slug) : undefined
  const live = sessions.data?.length ?? 0

  async function makeLink() {
    const l = await issueLink.mutateAsync(undefined).catch(() => null)
    if (l) setLink(l)
  }

  return (
    <>
      <PageHeader
        title={u.name}
        description={
          <span className="flex flex-wrap items-center gap-2">
            {u.email} · joined {formatDate(u.created_at)}
            {u.org ? ` · ${u.team_role === 'owner' ? 'owner' : 'developer'} in ${u.org.name}` : ''}
            <StatusBadge user={u} />
          </span>
        }
        actions={
          <>
            {u.status !== 'disabled' ? (
              <Button variant="secondary" onClick={makeLink} disabled={issueLink.isPending}>
                <KeyRoundIcon aria-hidden="true" />
                {u.status === 'invited' ? 'New invite link' : 'Password-reset link'}
              </Button>
            ) : null}
            {live > 0 && !isSelf ? (
              <Button variant="secondary" onClick={() => setSigningOut(true)}>
                <LogOutIcon aria-hidden="true" />
                Sign out everywhere
              </Button>
            ) : null}
            {u.status === 'disabled' ? (
              <Button
                variant="secondary"
                onClick={() => update.mutate({ status: 'active' }, { onSuccess: () => toast.success(`${u.name} can sign in again`) })}
                disabled={update.isPending}
              >
                {update.isPending ? 'Letting them in…' : 'End suspension'}
              </Button>
            ) : u.status === 'active' && !isSelf ? (
              <Button variant="danger-outline" onClick={() => setDisabling(true)}>
                <BanIcon aria-hidden="true" />
                Suspend
              </Button>
            ) : null}
          </>
        }
      />
      {issueLink.error || update.error ? (
        <p className="m-0 text-[14px] text-destructive" role="alert">
          {errorMessage(issueLink.error ?? update.error)}
        </p>
      ) : null}

      <PageWithRail rail={<AccountRail user={u} isSelf={isSelf} onDelete={() => setDeleting(true)} />}>
        <Stats label={`${u.name} in numbers`}>
          <Stat label="Team" value={u.org ? 1 : 0} foot={u.org ? (u.team_role === 'owner' ? 'Owner' : 'Developer') : u.operator ? 'Super admin' : 'In no team'} />
          <Stat label="Projects they can reach" value={team ? team.projects.length : u.roles.length} foot={team ? `All in ${team.name}` : 'By their project roles'} />
          <Stat label="Last active" value={u.last_sign_in_at ? formatAgo(u.last_sign_in_at) : 'Never'} foot={u.last_sign_in_at ? formatWhen(u.last_sign_in_at) : undefined} />
          <Stat label="Signed in now" value={live} foot={live === 1 ? 'One session' : `${live} sessions`} />
        </Stats>
        {u.org ? (
          <Panel id="ud-team" title="Team">
            <Table stackBelow={520}>
              <TableHeader>
                <TableRow>
                  <TableHead>Team</TableHead>
                  <TableHead>Role</TableHead>
                  <TableHead className="text-right">Projects</TableHead>
                  <TableHead className="text-right">Devices</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                <TableRow>
                  <TableCell>
                    <span className="flex items-center gap-3">
                      <TeamTile name={u.org.name} />
                      <Link to={paths.adminTeam(u.org.slug)} className="text-heading no-underline hover:underline">
                        {u.org.name}
                      </Link>
                    </span>
                  </TableCell>
                  <TableCell>{u.team_role === 'owner' ? 'Owner' : 'Developer'}</TableCell>
                  <TableCell className="text-right tabular-nums">{team?.projects.length ?? '—'}</TableCell>
                  <TableCell className="text-right tabular-nums">{team?.devices.toLocaleString() ?? '—'}</TableCell>
                </TableRow>
              </TableBody>
            </Table>
          </Panel>
        ) : null}
        <SignInsPanel user={u} />
        {u.org ? null : <RolesCard key={u.roles.map((r) => `${r.project}:${r.role}`).join(',')} user={u} />}
        <ActivityCard user={u} />
      </PageWithRail>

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
        open={signingOut}
        onOpenChange={setSigningOut}
        title={`Sign ${u.name} out everywhere?`}
        description="Every console and product session for this account ends now, including refresh tokens. They can sign in again."
        confirmLabel="Sign out everywhere"
        onConfirm={() => revoke.mutateAsync(undefined)}
      />
      <ConfirmDialog
        open={disabling}
        onOpenChange={setDisabling}
        title={`Suspend ${u.name}?`}
        description="They're signed out everywhere and can't sign in until you end the suspension. Their team and roles are kept."
        confirmLabel="Suspend"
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
