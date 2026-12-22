// Super users: the people who run this Floor, with accounts of their own (not customers'), and
// your own tokens for the CLI and scripts. Adding or turning one off asks for a fresh code from
// your authenticator app when the last one is over 15 minutes old.

import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { CopyIcon, PlusIcon } from 'lucide-react'
import { useState } from 'react'
import type * as React from 'react'

import { Fact, PageWithRail, Panel, PersonChip, Rail, RailSection } from '@/components/admin/parts'
import { PageHeader } from '@/components/layout/PageHeader'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Input, Label } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { toast } from '@/components/ui/toast'
import { type SuperUser, api, errorMessage } from '@/lib/api'
import { useMe } from '@/lib/queries'
import { formatAgo, formatDate } from '@/lib/utils'

function Status({ u }: { u: SuperUser }) {
  if (u.status === 'disabled') return <Badge tone="danger">Turned off</Badge>
  if (u.status === 'invited') return <Badge tone="info">Invited</Badge>
  if (!u.totp && u.passkeys === 0) return <Badge tone="warning">No second factor yet</Badge>
  return <Badge tone="success">Active</Badge>
}

function copy(text: string) {
  navigator.clipboard
    .writeText(text)
    .then(() => toast.success('Copied'))
    .catch(() => toast.error("Couldn't copy: select it and copy it yourself"))
}

/** A link or token shown once: it isn't kept anywhere, so copy it now. */
function Once({ title, about, value, onClose }: { title: string; about: string; value: string | null; onClose: () => void }) {
  return (
    <Dialog open={!!value} onOpenChange={(o) => (o ? null : onClose())}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{title}</DialogTitle>
        </DialogHeader>
        <p className="m-0 text-[14px] text-subtle">{about}</p>
        <div className="flex items-center gap-2 rounded-lg border border-border bg-inner p-2.5">
          <code data-agent-secret className="min-w-0 flex-1 font-mono text-[13px] break-all">
            {value}
          </code>
          <Button variant="secondary" size="sm" onClick={() => value && copy(value)} aria-label="Copy">
            <CopyIcon aria-hidden="true" />
          </Button>
        </div>
        <DialogFooter>
          <Button onClick={onClose}>Done</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

function AddDialog({ open, onOpenChange, onLink }: { open: boolean; onOpenChange: (o: boolean) => void; onLink: (link: string) => void }) {
  const qc = useQueryClient()
  const [email, setEmail] = useState('')
  const [name, setName] = useState('')
  const add = useMutation({
    mutationFn: () => api.addSuperUser(email.trim(), name.trim()),
    onSuccess: (r) => {
      void qc.invalidateQueries({ queryKey: ['superusers'] })
      onOpenChange(false)
      setEmail('')
      setName('')
      onLink(r.link)
    },
  })
  function submit(e: React.FormEvent) {
    e.preventDefault()
    add.mutate()
  }
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent>
        <form onSubmit={submit} className="flex flex-col gap-4">
          <DialogHeader>
            <DialogTitle>Add a super user</DialogTitle>
          </DialogHeader>
          <p className="m-0 text-[14px] text-subtle">
            They get everything in this admin panel. You'll get an invite link to send them yourself: it works once, for 24 hours.
          </p>
          <div className="flex flex-col gap-1.5">
            <Label htmlFor="su-name">Name</Label>
            <Input id="su-name" value={name} onChange={(e) => setName(e.target.value)} autoFocus />
          </div>
          <div className="flex flex-col gap-1.5">
            <Label htmlFor="su-email">Email</Label>
            <Input id="su-email" type="email" value={email} onChange={(e) => setEmail(e.target.value)} />
          </div>
          {add.error ? (
            <p className="m-0 text-[14px] text-destructive" role="alert">
              {errorMessage(add.error)}
            </p>
          ) : null}
          <DialogFooter>
            <Button type="button" variant="secondary" onClick={() => onOpenChange(false)}>
              Cancel
            </Button>
            <Button type="submit" disabled={add.isPending || !email.trim() || !name.trim()} data-agent-confirm="adds a super user">
              {add.isPending ? 'Adding…' : 'Add and get the invite link'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

function TokenDialog({ open, onOpenChange, onMade }: { open: boolean; onOpenChange: (o: boolean) => void; onMade: (t: string) => void }) {
  const qc = useQueryClient()
  const [name, setName] = useState('')
  const [scope, setScope] = useState<'read' | 'write'>('read')
  const [days, setDays] = useState('30')
  const make = useMutation({
    mutationFn: () => api.addSuperUserToken(name.trim(), scope, Number(days)),
    onSuccess: (r) => {
      void qc.invalidateQueries({ queryKey: ['superuser-tokens'] })
      onOpenChange(false)
      setName('')
      onMade(r.token)
    },
  })
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent>
        <form
          onSubmit={(e) => {
            e.preventDefault()
            make.mutate()
          }}
          className="flex flex-col gap-4"
        >
          <DialogHeader>
            <DialogTitle>New token</DialogTitle>
          </DialogHeader>
          <p className="m-0 text-[14px] text-subtle">For the CLI and scripts. It works on the admin API as you, and always runs out.</p>
          <div className="flex flex-col gap-1.5">
            <Label htmlFor="sut-name">Name</Label>
            <Input id="sut-name" placeholder="Release CI" value={name} onChange={(e) => setName(e.target.value)} autoFocus />
          </div>
          <div className="grid grid-cols-2 gap-3">
            <div className="flex flex-col gap-1.5">
              <Label htmlFor="sut-scope">It may</Label>
              <Select
                id="sut-scope"
                aria-label="It may"
                value={scope}
                onValueChange={(v) => setScope(v as 'read' | 'write')}
                options={[
                  { value: 'read', label: 'Look only' },
                  { value: 'write', label: 'Look and change' },
                ]}
              />
            </div>
            <div className="flex flex-col gap-1.5">
              <Label htmlFor="sut-days">Runs out after</Label>
              <Select
                id="sut-days"
                aria-label="Runs out after"
                value={days}
                onValueChange={setDays}
                options={[
                  { value: '7', label: '7 days' },
                  { value: '30', label: '30 days' },
                  { value: '90', label: '90 days' },
                ]}
              />
            </div>
          </div>
          {make.error ? (
            <p className="m-0 text-[14px] text-destructive" role="alert">
              {errorMessage(make.error)}
            </p>
          ) : null}
          <DialogFooter>
            <Button type="button" variant="secondary" onClick={() => onOpenChange(false)}>
              Cancel
            </Button>
            <Button type="submit" disabled={make.isPending || !name.trim()}>
              {make.isPending ? 'Making…' : 'Make the token'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

/** A link back in for someone else: a new password, and a new authenticator app if they lost theirs. */
function ResetDialog({ user, onClose, onLink }: { user: SuperUser | null; onClose: () => void; onLink: (link: string) => void }) {
  const qc = useQueryClient()
  const [lost, setLost] = useState(false)
  const reset = useMutation({
    mutationFn: (id: string) => api.superUserLink(id, lost),
    onSuccess: (r) => {
      void qc.invalidateQueries({ queryKey: ['superusers'] })
      close()
      onLink(r.link)
    },
  })
  function close() {
    setLost(false)
    reset.reset()
    onClose()
  }
  const second = user ? secondFactor(user) : 'None'
  return (
    <Dialog open={!!user} onOpenChange={(o) => (o ? null : close())}>
      <DialogContent>
        <form
          onSubmit={(e) => {
            e.preventDefault()
            if (user) reset.mutate(user.id)
          }}
          className="flex flex-col gap-4"
        >
          <DialogHeader>
            <DialogTitle>Reset {user?.name}'s sign-in</DialogTitle>
          </DialogHeader>
          <p className="m-0 text-[14px] text-subtle">You'll get a link to send them yourself. With it they choose a new password, which signs them out everywhere.</p>
          {second !== 'None' ? (
            <label htmlFor="su-lost" className="flex cursor-pointer items-start gap-2.5 rounded-lg border border-border bg-inner p-3">
              <Checkbox id="su-lost" checked={lost} onCheckedChange={(v) => setLost(v === true)} className="mt-0.5" />
              <span className="flex flex-col gap-0.5">
                <span className="text-[14px] text-foreground">They lost their phone or passkey too</span>
                <span className="text-[13px] text-muted-foreground">
                  Removes {second.toLowerCase()} and signs them out now. The link sets up a new authenticator app. Check it's really them asking first.
                </span>
              </span>
            </label>
          ) : null}
          {reset.error ? (
            <p className="m-0 text-[14px] text-destructive" role="alert">
              {errorMessage(reset.error)}
            </p>
          ) : null}
          <DialogFooter>
            <Button type="button" variant="secondary" onClick={close}>
              Cancel
            </Button>
            <Button type="submit" disabled={reset.isPending} data-agent-confirm="resets a super user's sign-in">
              {reset.isPending ? 'Making…' : 'Get the reset link'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

/** What they finish signing in with, after the password: "Authenticator app, 1 passkey". */
function secondFactor(u: SuperUser): string {
  const has = [u.totp ? 'Authenticator app' : null, u.passkeys ? `${u.passkeys} ${u.passkeys === 1 ? 'passkey' : 'passkeys'}` : null]
  return has.filter(Boolean).join(', ') || 'None'
}

export function SuperUsers() {
  const qc = useQueryClient()
  const me = useMe()
  const myId = me.data?.kind === 'user' ? me.data.user.id : null
  const list = useQuery({ queryKey: ['superusers'], queryFn: api.superUsers })
  const tokens = useQuery({ queryKey: ['superuser-tokens'], queryFn: api.superUserTokens, enabled: !!myId })
  const [adding, setAdding] = useState(false)
  const [making, setMaking] = useState(false)
  const [resetting, setResetting] = useState<SuperUser | null>(null)
  const [link, setLink] = useState<string | null>(null)
  const [secret, setSecret] = useState<string | null>(null)

  const status = useMutation({
    mutationFn: (v: { id: string; status: 'active' | 'disabled' }) => api.setSuperUserStatus(v.id, v.status),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['superusers'] }),
    onError: (e) => toast.error(errorMessage(e)),
  })
  const invite = useMutation({
    mutationFn: (id: string) => api.superUserLink(id),
    onSuccess: (r) => setLink(r.link),
    onError: (e) => toast.error(errorMessage(e)),
  })
  const revoke = useMutation({
    mutationFn: (id: string) => api.revokeSuperUserToken(id),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['superuser-tokens'] }),
    onError: (e) => toast.error(errorMessage(e)),
  })

  const rows = list.data ?? []
  return (
    <>
      <PageHeader
        title="Super users"
        description="The people who run this Floor. Their accounts are their own, apart from customers', and every sign-in needs a second factor."
        actions={
          <Button variant="secondary" onClick={() => setAdding(true)}>
            <PlusIcon aria-hidden="true" />
            Add a super user
          </Button>
        }
      />
      <PageWithRail
        rail={
          <Rail label="How super users sign in">
            <RailSection title="How they sign in">
              <Fact label="Password and a code">The code comes from an authenticator app, set up at the first sign-in.</Fact>
              <Fact label="Or a passkey">It counts as both.</Fact>
              <Fact label="Sessions">12 hours at most, and 30 minutes without use.</Fact>
            </RailSection>
            <RailSection title="Locked out">
              <p className="m-0 text-[13px] text-muted-foreground">
                Another super user resets their sign-in here. With nobody left to ask, run <code className="font-mono text-[12px]">sudo floor-superuser &lt;email&gt;</code> on
                Floor's server for a link.
              </p>
            </RailSection>
            <RailSection title="Careful changes">
              <p className="m-0 text-[13px] text-muted-foreground">
                Adding, turning off or resetting a super user needs a code from the last 15 minutes. Sign out and in again if it's older.
              </p>
            </RailSection>
          </Rail>
        }
      >
        <Panel id="su-list" title="Super users" sub={list.data ? `${rows.length} on this Floor` : undefined}>
          {list.error ? <p className="m-0 p-4 text-[14px] text-destructive">{errorMessage(list.error)}</p> : null}
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>Name</TableHead>
                <TableHead>Status</TableHead>
                <TableHead>Second factor</TableHead>
                <TableHead className="whitespace-nowrap">Last signed in</TableHead>
                <TableHead className="text-right">
                  <span className="sr-only">Actions</span>
                </TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {rows.map((u) => (
                <TableRow key={u.id}>
                  <TableCell>
                    <div className="flex items-center gap-2.5">
                      <PersonChip name={u.name} />
                      <div className="flex min-w-0 flex-col">
                        <span className="font-medium text-foreground">
                          {u.name}
                          {u.id === myId ? <span className="font-normal text-muted-foreground"> (you)</span> : null}
                        </span>
                        <span className="text-[12.5px] text-muted-foreground">{u.email}</span>
                      </div>
                    </div>
                  </TableCell>
                  <TableCell>
                    <Status u={u} />
                  </TableCell>
                  <TableCell className="text-muted-foreground">
                    {secondFactor(u)}
                  </TableCell>
                  <TableCell className="whitespace-nowrap text-muted-foreground">{u.last_sign_in_at ? formatAgo(u.last_sign_in_at) : 'Never'}</TableCell>
                  <TableCell className="text-right">
                    {u.id === myId ? null : (
                      <div className="flex justify-end gap-2">
                        {u.status !== 'disabled' ? (
                          <Button
                            variant="secondary"
                            size="sm"
                            onClick={() => (u.status === 'invited' ? invite.mutate(u.id) : setResetting(u))}
                            disabled={invite.isPending}
                          >
                            {u.status === 'invited' ? 'New invite link' : 'Reset sign-in'}
                          </Button>
                        ) : null}
                        <Button
                          variant={u.status === 'disabled' ? 'secondary' : 'danger-outline'}
                          size="sm"
                          onClick={() => status.mutate({ id: u.id, status: u.status === 'disabled' ? 'active' : 'disabled' })}
                          disabled={status.isPending}
                          data-agent-confirm={u.status === 'disabled' ? 'turns a super user back on' : 'turns a super user off'}
                        >
                          {u.status === 'disabled' ? 'Turn on' : 'Turn off'}
                        </Button>
                      </div>
                    )}
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </Panel>

        {myId ? (
          <Panel
            id="su-tokens"
            title="Your tokens"
            sub="For the CLI and scripts on the admin API. Each one runs out, in 90 days at most."
            right={
              <Button variant="secondary" size="sm" onClick={() => setMaking(true)}>
                <PlusIcon aria-hidden="true" />
                New token
              </Button>
            }
          >
            {tokens.data?.length ? (
              <Table>
                <TableHeader>
                  <TableRow>
                    <TableHead>Name</TableHead>
                    <TableHead>May</TableHead>
                    <TableHead>Last used</TableHead>
                    <TableHead>Runs out</TableHead>
                    <TableHead className="text-right">
                      <span className="sr-only">Actions</span>
                    </TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody>
                  {tokens.data.map((t) => (
                    <TableRow key={t.id}>
                      <TableCell>
                        <span className="font-medium">{t.name}</span> <span className="font-mono text-[12.5px] text-muted-foreground">{t.prefix}…</span>
                      </TableCell>
                      <TableCell>{t.scope === 'write' ? 'Look and change' : 'Look only'}</TableCell>
                      <TableCell className="text-muted-foreground">{t.last_used_at ? formatAgo(t.last_used_at) : 'Never'}</TableCell>
                      <TableCell className="text-muted-foreground">{formatDate(t.expires_at)}</TableCell>
                      <TableCell className="text-right">
                        <Button
                          variant="danger-outline"
                          size="sm"
                          onClick={() => revoke.mutate(t.id)}
                          disabled={revoke.isPending}
                          data-agent-confirm="revokes a token"
                        >
                          Revoke
                        </Button>
                      </TableCell>
                    </TableRow>
                  ))}
                </TableBody>
              </Table>
            ) : (
              <p className="m-0 p-4 text-[14px] text-muted-foreground">No tokens yet.</p>
            )}
          </Panel>
        ) : null}
      </PageWithRail>

      <AddDialog open={adding} onOpenChange={setAdding} onLink={setLink} />
      <ResetDialog user={resetting} onClose={() => setResetting(null)} onLink={setLink} />
      <TokenDialog open={making} onOpenChange={setMaking} onMade={setSecret} />
      <Once
        title="Send this link"
        about="Send it to them yourself, for example in a direct message. It works once, for 24 hours, and isn't shown again."
        value={link}
        onClose={() => setLink(null)}
      />
      <Once title="Your new token" about="Copy it now: it isn't shown again. Revoke it here if it leaks." value={secret} onClose={() => setSecret(null)} />
    </>
  )
}
