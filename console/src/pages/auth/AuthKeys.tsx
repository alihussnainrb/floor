import { XIcon } from 'lucide-react'
import { useState } from 'react'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { CopyBlock } from '@/components/CopyBlock'
import { PageHeader } from '@/components/layout/PageHeader'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { toast } from '@/components/ui/toast'
import { errorMessage, type RedirectUrl } from '@/lib/api'
import { useAuthKeys, useRollAuthKey, useSetRedirectUrls } from '@/lib/queries'
import { useScopedProject } from '@/lib/scope'

function RedirectUrls({ slug, saved }: { slug: string; saved: RedirectUrl[] }) {
  const set = useSetRedirectUrls(slug)
  const [rows, setRows] = useState<RedirectUrl[] | null>(null)
  const list = rows ?? saved
  const dirty = rows !== null && JSON.stringify(rows) !== JSON.stringify(saved)
  const edit = (i: number, patch: Partial<RedirectUrl>) => setRows(list.map((r, j) => (j === i ? { ...r, ...patch } : r)))
  return (
    <Card aria-labelledby="ak-urls">
      <CardHeader>
        <CardTitle id="ak-urls">Where people may be sent back to</CardTitle>
        <Button variant="secondary" size="sm" onClick={() => setRows([...list, { url: '', note: '' }])}>
          Add a URL
        </Button>
      </CardHeader>
      <CardContent className="flex flex-col gap-3">
        <p className="m-0 text-[14px] text-subtle">
          Links in emails (confirm, reset, invite, magic link) only return to these. A URL ending in * allows anything under it.
          Anything else is refused.
        </p>
        {list.length === 0 ? <p className="m-0 text-[15px] text-subtle">None yet: links can&apos;t be sent until there&apos;s one.</p> : null}
        {list.map((r, i) => (
          <div key={i} className="flex flex-wrap items-center gap-2">
            <label htmlFor={`ak-url-${i}`} className="sr-only">
              URL
            </label>
            <Input
              id={`ak-url-${i}`}
              className="min-w-[260px] flex-[2_1_320px] font-mono text-[13px]"
              placeholder="https://sac.example.com/*"
              value={r.url}
              onChange={(e) => edit(i, { url: e.target.value })}
            />
            <label htmlFor={`ak-note-${i}`} className="sr-only">
              What it is
            </label>
            <Input
              id={`ak-note-${i}`}
              className="min-w-[160px] flex-[1_1_180px]"
              placeholder="the web app"
              value={r.note}
              onChange={(e) => edit(i, { note: e.target.value })}
            />
            <Button variant="secondary" size="icon" aria-label={`Remove ${r.url || 'this URL'}`} onClick={() => setRows(list.filter((_, j) => j !== i))}>
              <XIcon className="size-4" aria-hidden="true" />
            </Button>
          </div>
        ))}
        {set.error ? (
          <p className="m-0 text-[14px] text-destructive" role="alert">
            {errorMessage(set.error)}
          </p>
        ) : null}
        {dirty ? (
          <div className="flex justify-end gap-2">
            <Button variant="secondary" onClick={() => setRows(null)}>
              Discard
            </Button>
            <Button
              disabled={set.isPending}
              onClick={async () => {
                const ok = await set.mutateAsync(list.filter((r) => r.url.trim())).then(() => true, () => false)
                if (ok) {
                  setRows(null)
                  toast.success('Redirect URLs saved')
                }
              }}
            >
              Save
            </Button>
          </div>
        ) : null}
      </CardContent>
    </Card>
  )
}

/** Auth › Keys and URLs. */
export function AuthKeys() {
  const { project, loading } = useScopedProject()
  const slug = project?.slug ?? ''
  const keys = useAuthKeys(slug)
  const roll = useRollAuthKey(slug)
  const [rolling, setRolling] = useState(false)
  if (loading || !project) return <p className="text-muted-foreground">Loading…</p>
  if (keys.error) return <p className="text-destructive">{errorMessage(keys.error)}</p>
  if (!keys.data) return <p className="text-muted-foreground">Loading…</p>
  const k = keys.data
  const origin = k.auth_url.replace(/\/auth\/v1\/.*$/, '')

  return (
    <>
      <PageHeader
        title="Keys and URLs"
        description={`What ${project.name}'s apps need to reach its Auth, and where Floor may send people back to.`}
      />
      <Card aria-labelledby="ak-apps">
        <CardHeader>
          <CardTitle id="ak-apps">For the apps</CardTitle>
        </CardHeader>
        <CardContent className="flex flex-col gap-4">
          <div className="flex flex-col gap-1.5">
            <span className="text-[14px] font-medium text-heading">Auth URL</span>
            <CopyBlock text={k.auth_url} label="the auth URL" />
          </div>
          <div className="flex flex-col gap-1.5">
            <div className="flex items-center gap-2">
              <span className="flex-1 text-[14px] font-medium text-heading">Publishable key</span>
              <Button variant="secondary" size="sm" onClick={() => setRolling(true)}>
                Roll
              </Button>
            </div>
            <CopyBlock text={k.publishable_key} label="the publishable key" />
            <span className="text-[13px] text-subtle">Safe in a browser or a phone app: it names the project and opens nothing by itself.</span>
          </div>
          <CopyBlock
            label="the client setup"
            text={`import { createAuth } from '@inlights/floor'\nconst auth = createAuth({ url: '${origin}', project: '${slug}', key: '${k.publishable_key}' })`}
          />
        </CardContent>
      </Card>

      <RedirectUrls slug={slug} saved={k.redirect_urls} />

      <Card aria-labelledby="ak-servers">
        <CardHeader>
          <CardTitle id="ak-servers">For servers</CardTitle>
        </CardHeader>
        <CardContent>
          <p className="m-0 text-[15px] text-foreground">
            {project.name}&apos;s backend needs no key: cx.user() checks every token itself. Anything else that must check one can
            use the signing keys at <code className="font-mono text-[13px] break-all">{k.auth_url}/.well-known/jwks.json</code>.
          </p>
        </CardContent>
      </Card>

      <ConfirmDialog
        open={rolling}
        onOpenChange={setRolling}
        title="Roll the publishable key?"
        description="The old key stops working at once: every app using it must get the new one before people can sign in again."
        confirmLabel="Roll the key"
        onConfirm={() => roll.mutateAsync()}
      />
    </>
  )
}
