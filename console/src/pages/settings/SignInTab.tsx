import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { LockIcon, MailIcon, PlusIcon } from 'lucide-react'
import { useState } from 'react'
import type * as React from 'react'

import { GithubMark } from '@/components/brand/GithubMark'
import { useConfirm } from '@/components/Confirm'
import { PageHeader } from '@/components/layout/PageHeader'
import { Alert } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardHeader, CardTitle } from '@/components/ui/card'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Field, Input } from '@/components/ui/input'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { SkeletonRows } from '@/components/ui/skeleton'
import { type Passkey, api, errorMessage } from '@/lib/api'
import { usePaneCrumb } from '@/lib/crumb'
import { addPasskey, deviceName, passkeyError, passkeysSupported } from '@/lib/passkeys'
import { useMe } from '@/lib/queries'
import { formatAgo, formatDate } from '@/lib/utils'

const KEY = ['auth', 'passkeys']

function AddPasskeyDialog({ open, onOpenChange }: { open: boolean; onOpenChange: (o: boolean) => void }) {
  const qc = useQueryClient()
  const [name, setName] = useState(deviceName)
  const [error, setError] = useState<string | null>(null)
  const add = useMutation({
    mutationFn: (n: string) => addPasskey(n),
    onSuccess: () => qc.invalidateQueries({ queryKey: KEY }),
    meta: { success: (p) => `Added ${(p as Passkey).name}` },
  })

  function close(o: boolean) {
    onOpenChange(o)
    if (!o) {
      setName(deviceName())
      setError(null)
      add.reset()
    }
  }

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    setError(null)
    try {
      await add.mutateAsync(name.trim() || deviceName())
      close(false)
    } catch (err) {
      setError(passkeyError(err) ?? errorMessage(err))
    }
  }

  return (
    <Dialog open={open} onOpenChange={close}>
      <DialogContent className="max-w-[480px]">
        <DialogHeader>
          <DialogTitle>Add a passkey</DialogTitle>
          <DialogDescription>
            Your device asks for its PIN, fingerprint or face, then keeps a key only it holds. Floor stores the public half.
          </DialogDescription>
        </DialogHeader>
        <form onSubmit={submit} className="flex flex-col gap-4" noValidate>
          <Field label="Name" htmlFor="passkey-name" hint="So you can tell your passkeys apart.">
            <Input id="passkey-name" value={name} maxLength={100} onChange={(e) => setName(e.target.value)} />
          </Field>
          {error ? <Alert tone="danger">{error}</Alert> : null}
          <DialogFooter>
            <Button variant="secondary" onClick={() => close(false)}>
              Cancel
            </Button>
            <Button type="submit" disabled={add.isPending}>
              {add.isPending ? 'Waiting for your device…' : 'Add passkey'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

/** One way into this Floor besides passkeys, and whether it's on. */
function Way({ icon, name, note, on }: { icon: React.ReactNode; name: string; note: string; on: boolean }) {
  return (
    <li className="flex items-center gap-3.5 border-b border-divider px-4 py-3 last:border-b-0">
      <span aria-hidden="true" className="grid size-8 shrink-0 place-items-center rounded-lg bg-muted text-muted-foreground">
        {icon}
      </span>
      <div className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span className="text-[14px] font-medium text-ink">{name}</span>
        <span className="text-[13.5px] text-muted-foreground">{note}</span>
      </div>
      <Badge tone={on ? 'success' : 'neutral'}>{on ? 'On' : 'Off'}</Badge>
    </li>
  )
}

/** The signed-in person's ways in: their passkeys, and the others this Floor offers. */
export function SignInPage() {
  usePaneCrumb('Sign-in')
  const me = useMe()
  const user = me.data?.kind === 'user' ? me.data.user : null
  const isUser = !!user
  const passkeys = useQuery({ queryKey: KEY, queryFn: api.passkeys, enabled: isUser })
  const methods = useQuery({ queryKey: ['auth', 'methods'], queryFn: api.signInMethods, staleTime: 60_000 })
  const qc = useQueryClient()
  const confirm = useConfirm()
  const [adding, setAdding] = useState(false)
  const supported = passkeysSupported()
  const m = methods.data
  const passkeysOn = m?.passkey === true
  // How to turn a way on is for whoever runs this Floor; anyone else sees only what they can use.
  const runs = !user || user.operator
  const why = !m
    ? null
    : !passkeysOn
      ? runs
        ? 'Passkeys are off on this Floor. Turn them on with passkeys = true under [sign_in] in floord.toml.'
        : 'Passkeys are off on this Floor.'
      : !isUser
        ? 'Passkeys belong to an account: sign in with your own to add one. The admin token belongs to no one.'
        : !supported
          ? 'This browser can’t make passkeys.'
          : null

  function remove(p: Passkey) {
    void confirm({
      title: `Remove ${p.name}?`,
      description: 'You won’t be able to sign in with it any more. The device may still list it; you can delete it there too.',
      confirmLabel: 'Remove passkey',
      destructive: true,
      onConfirm: async () => {
        await api.removePasskey(p.id)
        await qc.invalidateQueries({ queryKey: KEY })
      },
    })
  }

  return (
    <>
      <PageHeader
        title="Sign-in"
        description={user ? `How you get in as ${user.email}.` : 'The ways into this Floor.'}
        actions={
          passkeysOn ? (
            <Button onClick={() => setAdding(true)} disabled={!!why} aria-describedby={why ? 'pk-why' : undefined}>
              <PlusIcon className="size-4" aria-hidden="true" />
              Add a passkey
            </Button>
          ) : null
        }
      />
      <div className="flex flex-col gap-5">
        <Card aria-labelledby="si-passkeys" className="gap-0 overflow-hidden p-0">
          <CardHeader className="border-b border-divider">
            <CardTitle id="si-passkeys">Passkeys</CardTitle>
            <span className="text-[13px] text-muted-foreground">Your device’s PIN, fingerprint or face instead of a password</span>
          </CardHeader>
          {why ? (
            <p id="pk-why" className="m-0 px-4 py-4 text-[14px] text-muted-foreground">
              {why}
            </p>
          ) : null}
          {!isUser || (!passkeysOn && !passkeys.data?.length) ? null : passkeys.isPending ? (
            <SkeletonRows rows={2} />
          ) : passkeys.error ? (
            <div className="p-4">
              <Alert tone="danger">{errorMessage(passkeys.error)}</Alert>
            </div>
          ) : passkeys.data.length === 0 ? (
            why ? null : (
              <p className="m-0 px-4 py-4 text-[14px] text-muted-foreground">No passkeys yet. Add one on each device you use, so a lost one doesn’t lock you out.</p>
            )
          ) : (
            <Table stackBelow={560} stack="lines" className="text-[14px]">
              <TableHeader>
                <TableRow>
                  <TableHead>Passkey</TableHead>
                  <TableHead>Added</TableHead>
                  <TableHead>Last used</TableHead>
                  <TableHead>
                    <span className="sr-only">Actions</span>
                  </TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {passkeys.data.map((p) => (
                  <TableRow key={p.id}>
                    <TableCell>
                      <span className="flex flex-wrap items-center gap-2">
                        <span className="font-medium text-heading">{p.name}</span>
                        {p.synced ? <Badge tone="neutral">Synced</Badge> : null}
                      </span>
                    </TableCell>
                    <TableCell data-prefix="added " className="text-muted-foreground">
                      {formatDate(p.created_at)}
                    </TableCell>
                    <TableCell data-prefix="used " className="text-muted-foreground">
                      {p.last_used_at ? formatAgo(p.last_used_at) : 'Never'}
                    </TableCell>
                    <TableCell data-actions className="text-right">
                      <Button variant="danger-outline" size="sm" aria-label={`Remove ${p.name}`} onClick={() => remove(p)}>
                        Remove
                      </Button>
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          )}
        </Card>
        <Card aria-labelledby="si-ways" className="gap-0 overflow-hidden p-0">
          <CardHeader className="border-b border-divider">
            <CardTitle id="si-ways">Other ways in</CardTitle>
          </CardHeader>
          {methods.isPending ? (
            <SkeletonRows rows={3} />
          ) : (
            <ul className="m-0 flex list-none flex-col p-0">
              <Way icon={<LockIcon className="size-4" />} name="Email and password" note="The one you set when you joined. A super admin can send you a link to set a new one." on />
              {m?.email_link || runs ? (
                <Way
                  icon={<MailIcon className="size-4" />}
                  name="A link by email"
                  note={m?.email_link ? 'Works once, for 15 minutes.' : 'Needs an email provider that sends for all projects.'}
                  on={!!m?.email_link}
                />
              ) : null}
              {m?.github || runs ? (
                <Way
                  icon={<GithubMark />}
                  name="GitHub"
                  note={m?.github ? 'The first time, it links the GitHub account with your verified email.' : 'Needs a GitHub OAuth app under [sign_in.github] in floord.toml.'}
                  on={!!m?.github}
                />
              ) : null}
            </ul>
          )}
        </Card>
      </div>
      <AddPasskeyDialog open={adding} onOpenChange={setAdding} />
    </>
  )
}
