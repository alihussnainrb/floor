import { EllipsisIcon, PlusIcon } from 'lucide-react'
import { useState } from 'react'
import type * as React from 'react'

import { useConfirm } from '@/components/Confirm'
import { CopyBlock } from '@/components/CopyBlock'
import { LoadError } from '@/components/layout/LoadError'
import { PageHeader } from '@/components/layout/PageHeader'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { Field, Input } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import { toast } from '@/components/ui/toast'
import { SkeletonRows } from '@/components/ui/skeleton'
import { errorMessage, type TeamInvited, type TeamMember, type TeamRole } from '@/lib/api'
import { useInviteToTeam, useRemoveFromTeam, useResendTeamInvite, useSetTeamRole, useTeam } from '@/lib/queries'
import { initials, whenIn } from '@/lib/utils'

const ROLES: { value: TeamRole; label: string; blurb: string }[] = [
  { value: 'developer', label: 'Developer', blurb: 'Works on all the team’s projects.' },
  { value: 'owner', label: 'Owner', blurb: 'Also invites people, changes roles and takes people out.' },
]

const roleLabel = (r: TeamRole) => ROLES.find((x) => x.value === r)?.label ?? r
const emailOk = (e: string) => /^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(e.trim())

/** A customer's team: everyone in it sees who's there; owners invite and manage. */
export function Team() {
  const team = useTeam()
  const [inviting, setInviting] = useState(false)
  const owner = team.data?.role === 'owner'

  return (
    <>
      <PageHeader
        title="Team"
        description={
          owner
            ? 'Everyone here works on all your team’s projects. Owners also decide who’s in the team.'
            : 'Everyone here works on all your team’s projects. Ask an owner to invite someone.'
        }
        actions={
          owner ? (
            <Button onClick={() => setInviting(true)}>
              <PlusIcon className="size-[18px]" aria-hidden="true" />
              Invite someone
            </Button>
          ) : null
        }
      />
      <Card aria-labelledby="team-people" className="overflow-hidden">
        <h2 id="team-people" className="m-0 px-4 py-4 text-base font-medium text-heading">
          People
          {team.data ? <span className="ml-2 font-normal text-muted-foreground">{team.data.members.length}</span> : null}
        </h2>
        {team.isLoadingError ? (
          <LoadError error={team.error} what="your team" />
        ) : !team.data ? (
          <SkeletonRows />
        ) : (
          <ul className="m-0 flex list-none flex-col p-0">
            {team.data.members.map((m) => (
              <MemberRow key={m.id} m={m} you={m.id === team.data.you} owner={owner} />
            ))}
          </ul>
        )}
      </Card>
      {owner && team.data?.members.length === 1 ? (
        <p className="m-0 mt-4 text-[14px] text-muted-foreground">
          Just you so far. Invite the people you build with: they get an email with a link to pick how they’ll sign in.
        </p>
      ) : null}
      <InviteDialog open={inviting} onOpenChange={setInviting} />
    </>
  )
}

function MemberRow({ m, you, owner }: { m: TeamMember; you: boolean; owner: boolean }) {
  const confirm = useConfirm()
  const setRole = useSetTeamRole()
  const remove = useRemoveFromTeam()
  const resend = useResendTeamInvite()
  const [link, setLink] = useState<TeamInvited | null>(null)

  async function changeRole(role: string) {
    if (role === m.role) return
    try {
      await setRole.mutateAsync({ id: m.id, role: role as TeamRole })
      toast.success(`${m.name} is ${role === 'owner' ? 'an owner' : 'a developer'} now`)
    } catch (e) {
      toast.error('Couldn’t change the role', errorMessage(e))
    }
  }

  async function sendAgain() {
    try {
      const res = await resend.mutateAsync(m.id)
      if (res.emailed) toast.success(`A new link went to ${m.email}`, 'Their old one doesn’t work any more.')
      else setLink(res)
    } catch (e) {
      toast.error('Couldn’t make a new link', errorMessage(e))
    }
  }

  return (
    <li className="flex flex-wrap items-center gap-x-[18px] gap-y-2 border-t border-divider px-4 py-3.5">
      <span
        aria-hidden="true"
        className="flex size-9 shrink-0 items-center justify-center rounded-full bg-muted text-[13px] font-medium text-heading"
      >
        {initials(m.name)}
      </span>
      <span className="flex min-w-0 flex-[2_1_220px] flex-col gap-0.5">
        <span className="flex flex-wrap items-center gap-2 text-[15px] font-medium text-ink">
          {m.name}
          {you ? <span className="text-[13px] font-normal text-muted-foreground">(you)</span> : null}
          {m.status === 'invited' ? <Badge tone="warning">Invited</Badge> : null}
        </span>
        <span className="truncate text-[14px] text-subtle">{m.email}</span>
      </span>
      <span className="flex-[1_1_160px] text-[14px] text-muted-foreground">
        {m.status === 'invited'
          ? `Invited ${whenIn(m.created_at)}`
          : m.last_sign_in_at
            ? `Signed in ${whenIn(m.last_sign_in_at)}`
            : 'Hasn’t signed in yet'}
      </span>
      <span className="flex items-center gap-1.5">
        {owner ? (
          <span className="w-[150px]">
            <Select
              id={`role-${m.id}`}
              className="w-full"
              aria-label={`${m.name}’s role`}
              value={m.role}
              onValueChange={changeRole}
              disabled={setRole.isPending}
              options={ROLES.map((r) => ({ value: r.value, label: r.label }))}
            />
          </span>
        ) : (
          <span className="w-[150px] text-[14px] text-heading">{roleLabel(m.role)}</span>
        )}
        {owner ? (
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button variant="ghost" size="icon" className="size-8" aria-label={`${m.name}: more`}>
                <EllipsisIcon className="size-4" />
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end">
              {m.status === 'invited' ? (
                <>
                  <DropdownMenuItem onSelect={sendAgain}>Send a new link</DropdownMenuItem>
                  <DropdownMenuSeparator />
                </>
              ) : null}
              <DropdownMenuItem
                tone="danger"
                onSelect={() =>
                  confirm({
                    title: you ? 'Leave the team?' : `Take ${m.name} out of the team?`,
                    description: you
                      ? 'You’re signed out at once and can’t open the team’s projects any more. An owner can invite you back.'
                      : `${m.name} is signed out at once and can’t open the team’s projects any more. You can invite them back later.`,
                    confirmLabel: you ? 'Leave the team' : 'Take them out',
                    onConfirm: () => remove.mutateAsync(m.id),
                  })
                }
              >
                {you ? 'Leave the team' : 'Take out of the team'}
              </DropdownMenuItem>
            </DropdownMenuContent>
          </DropdownMenu>
        ) : null}
      </span>
      <LinkDialog result={link} onClose={() => setLink(null)} />
    </li>
  )
}

function InviteDialog({ open, onOpenChange }: { open: boolean; onOpenChange: (open: boolean) => void }) {
  const invite = useInviteToTeam()
  const [email, setEmail] = useState('')
  const [name, setName] = useState('')
  const [role, setRole] = useState<TeamRole>('developer')
  const [touched, setTouched] = useState(false)
  const error = emailOk(email) ? null : 'Enter their email address.'

  function reset() {
    setEmail('')
    setName('')
    setRole('developer')
    setTouched(false)
    invite.reset()
  }

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    setTouched(true)
    if (error) return
    const res = await invite.mutateAsync({ email: email.trim(), name: name.trim() || undefined, role }).catch(() => null)
    if (!res) return
    onOpenChange(false)
    reset()
    if (res.emailed) toast.success(`Invited ${res.member.email}`, 'They’ll get an email with their link.')
    else setShown(res)
  }

  // The link, when Floor couldn't email it, outlives the form.
  const [shown, setShown] = useState<TeamInvited | null>(null)
  const blurb = ROLES.find((r) => r.value === role)?.blurb

  return (
    <>
      <Dialog
        open={open}
        onOpenChange={(o) => {
          onOpenChange(o)
          if (!o) reset()
        }}
      >
        <DialogContent className="max-w-[520px]">
          <DialogHeader>
            <DialogTitle>Invite someone</DialogTitle>
            <DialogDescription>
              They get an email with a link that works once, for 7 days, and pick how they’ll sign in.
            </DialogDescription>
          </DialogHeader>
          <form onSubmit={submit} className="flex flex-col gap-4" noValidate>
            <Field label="Email" htmlFor="ti-email" error={touched ? error : null}>
              <Input
                id="ti-email"
                type="email"
                value={email}
                onChange={(e) => setEmail(e.target.value)}
                placeholder="name@company.com"
                autoFocus
              />
            </Field>
            <div className="grid grid-cols-[repeat(auto-fit,minmax(200px,1fr))] gap-3.5">
              <Field label="Name (optional)" htmlFor="ti-name">
                <Input id="ti-name" value={name} onChange={(e) => setName(e.target.value)} />
              </Field>
              <Field label="Role" htmlFor="ti-role">
                <Select
                  id="ti-role"
                  value={role}
                  onValueChange={(v) => setRole(v as TeamRole)}
                  options={ROLES.map((r) => ({ value: r.value, label: r.label }))}
                />
              </Field>
            </div>
            <p className="m-0 -mt-1 text-[14px] text-muted-foreground">{blurb}</p>
            {invite.error ? (
              <p className="m-0 text-[14px] text-destructive" role="alert">
                {errorMessage(invite.error)}
              </p>
            ) : null}
            <DialogFooter>
              <Button variant="secondary" onClick={() => onOpenChange(false)}>
                Cancel
              </Button>
              <Button type="submit" disabled={invite.isPending}>
                {invite.isPending ? 'Inviting…' : 'Send invite'}
              </Button>
            </DialogFooter>
          </form>
        </DialogContent>
      </Dialog>
      <LinkDialog result={shown} onClose={() => setShown(null)} />
    </>
  )
}

/** When Floor couldn't email a link, the owner sends it themselves. */
function LinkDialog({ result, onClose }: { result: TeamInvited | null; onClose: () => void }) {
  return (
    <Dialog open={!!result?.link} onOpenChange={(o) => (o ? null : onClose())}>
      <DialogContent className="max-w-[560px]">
        <DialogHeader>
          <DialogTitle>Send {result?.member.name} their link</DialogTitle>
          <DialogDescription>
            Floor couldn’t email {result?.member.email}, so send it yourself. It works once, for 7 days.
          </DialogDescription>
        </DialogHeader>
        {result?.link ? <CopyBlock text={result.link} label="the invite link" /> : null}
        <DialogFooter>
          <Button onClick={onClose}>Done</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
