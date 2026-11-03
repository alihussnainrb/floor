import { CheckIcon, CopyIcon } from 'lucide-react'
import { useState } from 'react'
import type * as React from 'react'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { Field, Input, Textarea } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import { type ClientKind, errorMessage, type OidcClient } from '@/lib/api'
import { useClients, useCreateClient, useDeleteClient, useRotateClientSecret } from '@/lib/queries'

const kindLabel: Record<ClientKind, string> = {
  web: 'Web app · code + PKCE',
  native: 'Mobile app · code + PKCE',
  service: 'Service · client credentials',
}

function lines(raw: string) {
  return raw
    .split(/[\s,]+/)
    .map((s) => s.trim())
    .filter(Boolean)
}

/** A secret shown exactly once, with a copy button. */
function SecretOnce({ secret }: { secret: string }) {
  const [copied, setCopied] = useState(false)
  return (
    <div className="flex flex-col gap-2">
      <div className="flex items-stretch overflow-hidden rounded-md border border-input">
        <code className="min-w-0 flex-1 overflow-x-auto bg-background px-3 py-2.5 font-mono text-[13px] whitespace-nowrap text-heading select-all">
          {secret}
        </code>
        <Button
          variant="secondary"
          className="rounded-none border-0 border-l border-input"
          onClick={async () => {
            try {
              await navigator.clipboard.writeText(secret)
              setCopied(true)
              setTimeout(() => setCopied(false), 2000)
            } catch {
              // clipboard blocked: the text is selectable
            }
          }}
        >
          {copied ? <CheckIcon className="size-4" /> : <CopyIcon className="size-4" />}
          {copied ? 'Copied' : 'Copy'}
        </Button>
      </div>
      <p className="m-0 text-[13px] text-warning-ink">
        Store it in the product's secrets now. Floor only keeps a hash and can't show it again.
      </p>
    </div>
  )
}

function AddClientDialog({
  slug,
  host,
  open,
  onOpenChange,
}: {
  slug: string
  host: string | undefined
  open: boolean
  onOpenChange: (open: boolean) => void
}) {
  const create = useCreateClient(slug)
  const [kind, setKind] = useState<ClientKind>('web')
  const [clientId, setClientId] = useState<string | null>(null)
  const [name, setName] = useState('')
  const [redirects, setRedirects] = useState<string | null>(null)
  const [logout, setLogout] = useState('')
  const [secret, setSecret] = useState<string | null>(null)

  const suffix = kind === 'web' ? 'dashboard' : kind === 'native' ? 'mobile' : 'backend'
  const finalId = clientId ?? `${slug}-${suffix}`
  const defaultRedirect =
    kind === 'web'
      ? `https://${host ?? `${slug}.inlights.ai`}/auth/callback`
      : kind === 'native'
        ? `inlights-${slug}://auth/callback`
        : ''
  const finalRedirects = redirects ?? defaultRedirect

  function close(o: boolean) {
    onOpenChange(o)
    if (!o) {
      setKind('web')
      setClientId(null)
      setName('')
      setRedirects(null)
      setLogout('')
      setSecret(null)
      create.reset()
    }
  }

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    const res = await create
      .mutateAsync({
        client_id: finalId,
        name: name.trim() || finalId,
        kind,
        redirect_uris: kind === 'service' ? [] : lines(finalRedirects),
        post_logout_redirect_uris: kind === 'service' ? [] : lines(logout),
      })
      .catch(() => null)
    if (!res) return
    if (res.secret) setSecret(res.secret)
    else close(false)
  }

  return (
    <Dialog open={open} onOpenChange={close}>
      <DialogContent className="max-w-[560px]">
        <DialogHeader>
          <DialogTitle>{secret ? 'Service client created' : 'Add sign-in client'}</DialogTitle>
          {secret ? null : (
            <DialogDescription>
              An app that signs users in with their InLights account, or a backend that calls
              with its own identity.
            </DialogDescription>
          )}
        </DialogHeader>
        {secret ? (
          <>
            <SecretOnce secret={secret} />
            <DialogFooter>
              <Button onClick={() => close(false)}>Done</Button>
            </DialogFooter>
          </>
        ) : (
          <form onSubmit={submit} className="flex flex-col gap-4" noValidate>
            <Field label="Kind" htmlFor="cl-kind">
              <Select
                id="cl-kind"
                value={kind}
                onValueChange={(v) => {
                  setKind(v as ClientKind)
                  setClientId(null)
                  setRedirects(null)
                }}
                options={[
                  { value: 'web', label: 'Web app (dashboard)' },
                  { value: 'native', label: 'Mobile app (Expo)' },
                  { value: 'service', label: 'Service (product backend)' },
                ]}
              />
            </Field>
            <div className="grid grid-cols-[repeat(auto-fit,minmax(200px,1fr))] gap-3.5">
              <Field label="Client ID" htmlFor="cl-id" hint="Global; products put it in their config.">
                <Input
                  id="cl-id"
                  value={finalId}
                  onChange={(e) => setClientId(e.target.value.trim().toLowerCase())}
                  className="font-mono"
                />
              </Field>
              <Field label="Name" htmlFor="cl-name">
                <Input
                  id="cl-name"
                  value={name}
                  onChange={(e) => setName(e.target.value)}
                  placeholder="Street Lights dashboard"
                />
              </Field>
            </div>
            {kind !== 'service' ? (
              <>
                <Field
                  label="Redirect URIs"
                  htmlFor="cl-redirects"
                  hint="Exact match, one per line. https, or http://localhost for development."
                >
                  <Textarea
                    id="cl-redirects"
                    value={finalRedirects}
                    onChange={(e) => setRedirects(e.target.value)}
                    className="min-h-20"
                  />
                </Field>
                <Field
                  label="After sign-out (optional)"
                  htmlFor="cl-logout"
                  hint="Where /oauth/logout may send users back to."
                >
                  <Textarea
                    id="cl-logout"
                    value={logout}
                    onChange={(e) => setLogout(e.target.value)}
                    placeholder={kind === 'web' ? `https://${host ?? `${slug}.inlights.ai`}/` : ''}
                    className="min-h-16"
                  />
                </Field>
              </>
            ) : (
              <p className="m-0 text-[13px] text-subtle">
                Floor generates a secret and shows it once. The backend exchanges it for short-lived
                access tokens with the client credentials grant.
              </p>
            )}
            {create.error ? (
              <p className="m-0 text-[13px] text-destructive" role="alert">
                {errorMessage(create.error)}
              </p>
            ) : null}
            <DialogFooter>
              <Button variant="secondary" onClick={() => close(false)}>
                Cancel
              </Button>
              <Button type="submit" disabled={create.isPending}>
                {create.isPending ? 'Adding…' : 'Add client'}
              </Button>
            </DialogFooter>
          </form>
        )}
      </DialogContent>
    </Dialog>
  )
}

export function ClientsCard({ slug, host }: { slug: string; host: string | undefined }) {
  const clients = useClients(slug)
  const del = useDeleteClient(slug)
  const rotate = useRotateClientSecret(slug)
  const [adding, setAdding] = useState(false)
  const [deleting, setDeleting] = useState<OidcClient | null>(null)
  const [rotated, setRotated] = useState<{ client: string; secret: string } | null>(null)
  const list = clients.data ?? []

  return (
    <Card aria-labelledby="pd-oidc">
      <CardHeader>
        <CardTitle id="pd-oidc">Sign-in clients (OIDC)</CardTitle>
        <Button variant="secondary" size="sm" onClick={() => setAdding(true)}>
          Add client
        </Button>
      </CardHeader>
      <CardContent className="flex flex-col gap-2">
        {clients.error ? (
          <p className="m-0 text-destructive">{errorMessage(clients.error)}</p>
        ) : list.length === 0 && !clients.isPending ? (
          <p className="m-0 text-[13px] text-subtle">
            No clients yet. Add the product's dashboard so its users sign in with InLights accounts.
          </p>
        ) : (
          <ul className="m-0 list-none p-0">
            {list.map((c) => (
              <li key={c.id} className="border-b border-divider py-2.5 last:border-b-0">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <span className="font-bold text-heading">{c.client_id}</span>
                  <div className="flex items-center gap-1">
                    <Badge tone="neutral" className="border-transparent font-normal">
                      {kindLabel[c.kind]}
                    </Badge>
                    {c.kind === 'service' ? (
                      <button
                        type="button"
                        onClick={async () => {
                          const res = await rotate.mutateAsync(c.client_id).catch(() => null)
                          if (res) setRotated({ client: c.client_id, secret: res.secret })
                        }}
                        className="cursor-pointer rounded-sm px-2 py-1 text-[13px] font-semibold text-primary hover:bg-accent"
                      >
                        New secret
                      </button>
                    ) : null}
                    <button
                      type="button"
                      onClick={() => setDeleting(c)}
                      className="cursor-pointer rounded-sm px-2 py-1 text-[13px] font-semibold text-destructive hover:bg-destructive-bg"
                    >
                      Delete
                    </button>
                  </div>
                </div>
                <div className="mt-0.5 font-mono text-xs break-all text-muted-foreground">
                  {c.kind === 'service' ? `${c.name} · secret set` : c.redirect_uris.join(' · ')}
                </div>
              </li>
            ))}
          </ul>
        )}
        <p className="m-0 text-[13px] text-muted-foreground">
          Issuer <span className="font-mono">{window.location.origin}</span> · discovery at{' '}
          <span className="font-mono">/.well-known/openid-configuration</span>
        </p>
      </CardContent>

      <AddClientDialog slug={slug} host={host} open={adding} onOpenChange={setAdding} />
      <ConfirmDialog
        open={deleting !== null}
        onOpenChange={(o) => !o && setDeleting(null)}
        title={`Delete ${deleting?.client_id}?`}
        description="The app can no longer sign users in or get tokens. Tokens already issued expire within 15 minutes."
        confirmLabel="Delete client"
        typeToConfirm={deleting?.client_id}
        onConfirm={() => del.mutateAsync(deleting?.client_id ?? '')}
      />
      <Dialog open={rotated !== null} onOpenChange={(o) => !o && setRotated(null)}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>New secret for {rotated?.client}</DialogTitle>
            <DialogDescription>The previous secret stopped working.</DialogDescription>
          </DialogHeader>
          {rotated ? <SecretOnce secret={rotated.secret} /> : null}
          <DialogFooter>
            <Button onClick={() => setRotated(null)}>Done</Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </Card>
  )
}
