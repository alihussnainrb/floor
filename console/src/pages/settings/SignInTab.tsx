import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { PlusIcon } from 'lucide-react'
import { useState } from 'react'
import type * as React from 'react'

import { useConfirm } from '@/components/Confirm'
import { Alert } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Field, Input } from '@/components/ui/input'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { SkeletonRows } from '@/components/ui/skeleton'
import { type Passkey, api, errorMessage } from '@/lib/api'
import { addPasskey, deviceName, passkeyError, passkeysSupported } from '@/lib/passkeys'
import { useMe } from '@/lib/queries'
import { formatDate, formatWhen } from '@/lib/utils'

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

/** The signed-in operator's ways in: their passkeys (and, below, the others Floor offers). */
export function SignInTab() {
  const me = useMe()
  const isUser = me.data?.kind === 'user'
  const passkeys = useQuery({ queryKey: KEY, queryFn: api.passkeys, enabled: isUser })
  const methods = useQuery({ queryKey: ['auth', 'methods'], queryFn: api.signInMethods, staleTime: 60_000 })
  const qc = useQueryClient()
  const confirm = useConfirm()
  const [adding, setAdding] = useState(false)
  const supported = passkeysSupported()
  const passkeysOn = methods.data?.passkey === true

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

  const m = methods.data
  return (
    <div className="flex flex-col gap-5">
      <Card>
        <CardHeader className="flex-wrap items-center justify-between gap-3">
          <div>
            <CardTitle>Passkeys</CardTitle>
            <CardDescription>
              Sign in with your device’s PIN, fingerprint or face instead of a password. Each one works only on this Floor.
            </CardDescription>
          </div>
          <Button onClick={() => setAdding(true)} disabled={!isUser || !supported || !passkeysOn} aria-describedby={isUser && supported && passkeysOn ? undefined : 'pk-why'}>
            <PlusIcon className="size-4" aria-hidden="true" />
            Add a passkey
          </Button>
        </CardHeader>
        {me.data && methods.data && (!isUser || !supported || !passkeysOn) ? (
          <p id="pk-why" className="m-0 px-4 pb-3 text-[14px] text-muted-foreground">
            {!passkeysOn
              ? 'Passkeys are off on this Floor. A super admin turns them on with passkeys = true under [sign_in] in floord.toml.'
              : !isUser
                ? 'Passkeys belong to an account: sign in with your own to add one. The admin token belongs to no one.'
                : 'This browser can’t make passkeys.'}
          </p>
        ) : null}
        {!isUser ? null : passkeys.isPending ? (
          <SkeletonRows />
        ) : passkeys.error ? (
          <div className="px-4 pb-5">
            <Alert tone="danger">{errorMessage(passkeys.error)}</Alert>
          </div>
        ) : passkeys.data.length === 0 ? (
          <p className="m-0 px-4 pb-5 text-muted-foreground">
            No passkeys yet. Add one on each device you use, so a lost one doesn’t lock you out.
          </p>
        ) : (
          <Table stackBelow={520}>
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
                  <TableCell>{formatDate(p.created_at)}</TableCell>
                  <TableCell>{p.last_used_at ? formatWhen(p.last_used_at) : 'Never'}</TableCell>
                  <TableCell className="text-right">
                    <Button variant="danger-outline" size="sm" onClick={() => remove(p)}>
                      Remove
                    </Button>
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        )}
      </Card>
      <Card>
        <CardHeader>
          <div>
            <CardTitle>Other ways in</CardTitle>
            <CardDescription>What this Floor offers on its sign-in page, besides your passkeys.</CardDescription>
          </div>
        </CardHeader>
        <ul className="m-0 flex list-none flex-col gap-2 px-4 pb-5 text-[14px]">
          <li className="flex flex-wrap items-center gap-2">
            <span className="font-medium text-heading">A link by email</span>
            <Badge tone={m?.email_link ? 'success' : 'neutral'}>{m?.email_link ? 'On' : 'Off'}</Badge>
            <span className="text-muted-foreground">
              {m?.email_link ? 'Works once, for 15 minutes.' : 'Needs SMTP and an email sender for all projects.'}
            </span>
          </li>
          <li className="flex flex-wrap items-center gap-2">
            <span className="font-medium text-heading">GitHub</span>
            <Badge tone={m?.github ? 'success' : 'neutral'}>{m?.github ? 'On' : 'Off'}</Badge>
            <span className="text-muted-foreground">
              {m?.github
                ? 'The first time, it links the GitHub account with your verified email.'
                : 'Needs a GitHub OAuth app in [sign_in.github].'}
            </span>
          </li>
          <li className="flex flex-wrap items-center gap-2">
            <span className="font-medium text-heading">Email and password</span>
            <Badge tone="success">On</Badge>
          </li>
        </ul>
      </Card>
      <AddPasskeyDialog open={adding} onOpenChange={setAdding} />
    </div>
  )
}
