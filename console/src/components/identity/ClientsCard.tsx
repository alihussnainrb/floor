import { PlusIcon } from 'lucide-react'
import { useState } from 'react'
import type * as React from 'react'
import { Link } from 'react-router'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { SecretOnce } from '@/components/SecretOnce'
import { LoadError } from '@/components/layout/LoadError'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardHeader, CardTitle } from '@/components/ui/card'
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
import { SkeletonRows } from '@/components/ui/skeleton'
import { type ClientKind, errorMessage, type OidcClient } from '@/lib/api'
import { paths } from '@/lib/paths'
import { useClients, useCreateClient, useDeleteClient, useRotateClientSecret } from '@/lib/queries'
import { formatDate } from '@/lib/utils'

const HASH_NOTE = "Store it in the server's settings now. Floor only keeps a hash and can't show it again."

const kindLabel: Record<ClientKind, string> = {
  web: 'Web app',
  native: 'Mobile app',
  service: 'Server',
}

function lines(raw: string) {
  return raw
    .split(/[\s,]+/)
    .map((s) => s.trim())
    .filter(Boolean)
}

function AddClientDialog({
  slug,
  host,
  server = false,
  open,
  onOpenChange,
}: {
  slug: string
  host?: string
  /** A server's key, instead of an app people sign in to. */
  server?: boolean
  open: boolean
  onOpenChange: (open: boolean) => void
}) {
  const create = useCreateClient(slug)
  const first: ClientKind = server ? 'service' : 'web'
  const [kind, setKind] = useState<ClientKind>(first)
  const [clientId, setClientId] = useState<string | null>(null)
  const [name, setName] = useState('')
  const [redirects, setRedirects] = useState<string | null>(null)
  const [logout, setLogout] = useState('')
  const [secret, setSecret] = useState<string | null>(null)

  const suffix = kind === 'web' ? 'dashboard' : kind === 'native' ? 'mobile' : 'backend'
  const finalId = clientId ?? `${slug}-${suffix}`
  const defaultRedirect =
    kind === 'web'
      ? `https://${host ?? `${slug}.example.com`}/auth/callback`
      : kind === 'native'
        ? `${slug}-app://auth/callback`
        : ''
  const finalRedirects = redirects ?? defaultRedirect

  function close(o: boolean) {
    onOpenChange(o)
    if (!o) {
      setKind(first)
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
          <DialogTitle>{secret ? `${finalId} is ready` : server ? 'Add a server key' : 'Add a sign-in client'}</DialogTitle>
          <DialogDescription>
            {secret
              ? `The server signs in as ${finalId}, with this secret.`
              : server
                ? 'For a server or a script that calls Floor’s API for this project, with no person behind it.'
                : 'An app people open with their Floor account, like a dashboard for your own team.'}
          </DialogDescription>
        </DialogHeader>
        {secret ? (
          <>
            <SecretOnce secret={secret} note={HASH_NOTE} />
            <DialogFooter>
              <Button onClick={() => close(false)}>Done</Button>
            </DialogFooter>
          </>
        ) : (
          <form onSubmit={submit} className="flex flex-col gap-4" noValidate>
            {server ? null : (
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
                  ]}
                />
              </Field>
            )}
            <div className="grid grid-cols-[repeat(auto-fit,minmax(200px,1fr))] gap-3.5">
              <Field label="Client ID" htmlFor="cl-id" hint={server ? 'Goes with the secret, and can’t change.' : 'Goes in the app’s settings, and can’t change.'}>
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
                  placeholder={server ? 'Nightly report' : 'Street Lights dashboard'}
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
                    placeholder={kind === 'web' ? `https://${host ?? `${slug}.example.com`}/` : ''}
                    className="min-h-16"
                  />
                </Field>
              </>
            ) : (
              <p className="m-0 text-[14px] text-subtle">
                Floor makes a secret and shows it once. The server trades it for tokens that last 15 minutes; the SDKs do
                that by themselves.
              </p>
            )}
            {create.error ? (
              <p className="m-0 text-[14px] text-destructive" role="alert">
                {errorMessage(create.error)}
              </p>
            ) : null}
            <DialogFooter>
              <Button variant="secondary" onClick={() => close(false)}>
                Cancel
              </Button>
              <Button type="submit" disabled={create.isPending}>
                {create.isPending ? 'Adding…' : server ? 'Add key' : 'Add client'}
              </Button>
            </DialogFooter>
          </form>
        )}
      </DialogContent>
    </Dialog>
  )
}

/** A project's clients of one sort, each with what can be done to it, and the dialogs for that. */
function Clients({ slug, clients, empty }: { slug: string; clients: OidcClient[]; empty: React.ReactNode }) {
  const del = useDeleteClient(slug)
  const rotate = useRotateClientSecret(slug)
  // Each stays set while its dialog fades out; the `…Open` ones drive them.
  const [deleting, setDeleting] = useState<OidcClient | null>(null)
  const [deleteOpen, setDeleteOpen] = useState(false)
  const [rotating, setRotating] = useState<OidcClient | null>(null)
  const [rotateOpen, setRotateOpen] = useState(false)
  const [rotated, setRotated] = useState<{ client: string; secret: string } | null>(null)

  return (
    <>
      {clients.length === 0 ? (
        <p className="m-0 px-4 py-4 text-[14px] text-muted-foreground">{empty}</p>
      ) : (
        <ul className="m-0 list-none p-0">
          {clients.map((c) => (
            <li key={c.id} className="flex flex-wrap items-center gap-x-3 gap-y-1 border-b border-divider py-2.5 pr-2 pl-4 last:border-b-0">
              <span className="flex min-w-0 flex-[1_1_240px] flex-col gap-0.5">
                <span className="flex flex-wrap items-center gap-2">
                  <span className="font-mono text-[13px] font-medium break-all text-heading">{c.client_id}</span>
                  {c.kind === 'service' ? null : <Badge tone="neutral">{kindLabel[c.kind]}</Badge>}
                </span>
                <span className="text-[13px] break-all text-muted-foreground">
                  {[c.name === c.client_id ? null : c.name, ...(c.kind === 'service' ? [`Added ${formatDate(c.created_at)}`] : c.redirect_uris)].filter(Boolean).join(' · ')}
                </span>
              </span>
              <span className="flex items-center gap-1">
                {c.kind === 'service' ? (
                  <Button
                    variant="ghost"
                    size="sm"
                    aria-label={`New secret for ${c.client_id}`}
                    onClick={() => {
                      setRotating(c)
                      setRotateOpen(true)
                    }}
                  >
                    New secret
                  </Button>
                ) : null}
                <Button
                  variant="ghost"
                  size="sm"
                  aria-label={`Delete ${c.client_id}`}
                  onClick={() => {
                    setDeleting(c)
                    setDeleteOpen(true)
                  }}
                >
                  Delete
                </Button>
              </span>
            </li>
          ))}
        </ul>
      )}
      <ConfirmDialog
        open={deleteOpen}
        onOpenChange={setDeleteOpen}
        title={`Delete ${deleting?.client_id}?`}
        description={
          deleting?.kind === 'service'
            ? 'The server using it is cut off from Floor at once.'
            : 'People can’t sign in to the app any more. Whoever is in it now is out within 15 minutes.'
        }
        confirmLabel={deleting?.kind === 'service' ? 'Delete key' : 'Delete client'}
        typeToConfirm={deleting?.client_id}
        onConfirm={() => del.mutateAsync(deleting?.client_id ?? '')}
      />
      <ConfirmDialog
        open={rotateOpen}
        onOpenChange={setRotateOpen}
        title={`Make a new secret for ${rotating?.client_id}?`}
        description="The old one stops working at once, so the server can’t reach Floor until it has the new one."
        confirmLabel="Make a new secret"
        onConfirm={async () => {
          if (!rotating) return
          const res = await rotate.mutateAsync(rotating.client_id)
          setRotated({ client: rotating.client_id, secret: res.secret })
        }}
      />
      <Dialog open={rotated !== null} onOpenChange={(o) => !o && setRotated(null)}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>New secret for {rotated?.client}</DialogTitle>
            <DialogDescription>The one before it has stopped working.</DialogDescription>
          </DialogHeader>
          {rotated ? <SecretOnce secret={rotated.secret} note={HASH_NOTE} /> : null}
          <DialogFooter>
            <Button onClick={() => setRotated(null)}>Done</Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </>
  )
}

function Loaded({ slug, server, empty }: { slug: string; server: boolean; empty: React.ReactNode }) {
  const clients = useClients(slug)
  if (clients.isLoadingError) return <LoadError error={clients.error} what={server ? 'the server keys' : 'the sign-in clients'} />
  if (clients.isPending) return <SkeletonRows rows={1} />
  return <Clients slug={slug} clients={clients.data.filter((c) => (c.kind === 'service') === server)} empty={empty} />
}

/** The apps people open with their Floor account (OpenID Connect). */
export function ClientsCard({ slug, host }: { slug: string; host: string | undefined }) {
  const [adding, setAdding] = useState(false)
  return (
    <Card aria-labelledby="pd-oidc" className="gap-0 overflow-hidden p-0">
      <CardHeader className="border-b border-divider">
        <div className="flex min-w-0 flex-col gap-0.5">
          <CardTitle id="pd-oidc">Apps that sign in with Floor</CardTitle>
          <span className="text-[13px] text-muted-foreground">People open these with their Floor account.</span>
        </div>
        <Button variant="secondary" size="sm" onClick={() => setAdding(true)}>
          Add client
        </Button>
      </CardHeader>
      <Loaded
        slug={slug}
        server={false}
        empty={
          <>
            None yet. Add a dashboard or a tool your own team uses. Your product&apos;s users don&apos;t need this: they
            sign in through <Link to={paths.authMethods(slug)}>Auth</Link>.
          </>
        }
      />
      <AddClientDialog slug={slug} host={host} open={adding} onOpenChange={setAdding} />
    </Card>
  )
}

/** The project's keys for servers: an id and a secret they trade for short-lived tokens. */
export function ServerKeysCard({ slug }: { slug: string }) {
  const [adding, setAdding] = useState(false)
  return (
    <Card aria-labelledby="ak-server-keys" className="gap-0 overflow-hidden p-0">
      <CardHeader className="border-b border-divider">
        <div className="flex min-w-0 flex-col gap-0.5">
          <CardTitle id="ak-server-keys">Server keys</CardTitle>
          <span className="text-[13px] text-muted-foreground">For servers and scripts that call Floor&apos;s API for this project.</span>
        </div>
        <Button variant="secondary" size="sm" onClick={() => setAdding(true)}>
          <PlusIcon className="size-4" aria-hidden="true" />
          Add a key
        </Button>
      </CardHeader>
      <Loaded
        slug={slug}
        server
        empty={
          <>
            None yet. A backend on Floor&apos;s own framework doesn&apos;t need one. Anything else reads it from{' '}
            <code className="font-mono text-[13px] text-ink">FLOOR_CLIENT_ID</code> and{' '}
            <code className="font-mono text-[13px] text-ink">FLOOR_CLIENT_SECRET</code>.
          </>
        }
      />
      <AddClientDialog slug={slug} server open={adding} onOpenChange={setAdding} />
    </Card>
  )
}
