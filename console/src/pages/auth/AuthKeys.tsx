import { PlusIcon, RotateCcwIcon, XIcon } from 'lucide-react'
import type * as React from 'react'
import { useState } from 'react'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { CopyButton } from '@/components/CopyButton'
import { PageHeader } from '@/components/layout/PageHeader'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { toast } from '@/components/ui/toast'
import { errorMessage, type RedirectUrl } from '@/lib/api'
import { useAuthKeys, useRollAuthKey, useSetRedirectUrls } from '@/lib/queries'
import { useScopedProject } from '@/lib/scope'

function PanelHead({ id, title, note, children }: { id: string; title: string; note?: React.ReactNode; children?: React.ReactNode }) {
  return (
    <div className="flex flex-wrap items-center justify-between gap-3 border-b border-divider px-5 py-3.5">
      <div className="flex flex-col gap-0.5">
        <h2 id={id} className="m-0 text-[15px] font-medium text-heading">
          {title}
        </h2>
        {note ? <span className="text-[13px] text-muted-foreground">{note}</span> : null}
      </div>
      {children}
    </div>
  )
}

/** A value to copy, in a field-like box with an icon button. */
function Value({ text, label }: { text: string; label: string }) {
  return (
    <div data-agent-secret="" className="flex min-w-0 flex-1 items-center gap-2 rounded-lg border border-input bg-field py-1 pr-1 pl-3">
      <code className="min-w-0 flex-1 truncate font-mono text-[13px] text-ink" title={text}>
        {text}
      </code>
      <CopyButton text={text} label={label} />
    </div>
  )
}

function RedirectUrls({ slug, saved }: { slug: string; saved: RedirectUrl[] }) {
  const set = useSetRedirectUrls(slug)
  const [rows, setRows] = useState<RedirectUrl[] | null>(null)
  const list = rows ?? saved
  const dirty = rows !== null && JSON.stringify(rows) !== JSON.stringify(saved)
  const edit = (i: number, patch: Partial<RedirectUrl>) => setRows(list.map((r, j) => (j === i ? { ...r, ...patch } : r)))
  const cell = 'h-9 border-transparent bg-transparent hover:border-input focus:border-input focus:bg-field'
  return (
    <Card className="gap-0 overflow-hidden p-0" aria-labelledby="ak-urls">
      <PanelHead id="ak-urls" title="Where people may be sent back to" note="Links in emails and sign-in redirects go only to these. A * at the end matches anything under it.">
        <Button variant="secondary" size="sm" onClick={() => setRows([...list, { url: '', note: '' }])}>
          <PlusIcon className="size-4" aria-hidden="true" />
          Add a URL
        </Button>
      </PanelHead>
      {list.length === 0 ? (
        <p className="m-0 px-5 py-4 text-[13.5px] text-subtle">None yet: links can&apos;t be sent until there&apos;s one.</p>
      ) : (
        <table className="w-full border-collapse text-[14px]">
          <thead>
            <tr className="border-b border-divider text-left text-[12.5px] text-muted-foreground">
              <th className="px-5 py-2.5 font-normal">URL</th>
              <th className="px-3 py-2.5 font-normal">For</th>
              <th className="w-12" aria-label="Remove" />
            </tr>
          </thead>
          <tbody>
            {list.map((r, i) => (
              <tr key={i} className="border-divider [&:not(:last-child)]:border-b">
                <td className="py-1.5 pr-2 pl-3">
                  <Input
                    aria-label="URL"
                    className={`${cell} font-mono text-[13px]`}
                    placeholder="https://lights.yarrel.com/*"
                    value={r.url}
                    autoFocus={!r.url && i === list.length - 1 && rows !== null}
                    onChange={(e) => edit(i, { url: e.target.value })}
                  />
                </td>
                <td className="px-2 py-1.5">
                  <Input aria-label="What it is" className={cell} placeholder="The dashboard" value={r.note} onChange={(e) => edit(i, { note: e.target.value })} />
                </td>
                <td className="pr-3 text-right">
                  <Button variant="ghost" size="icon" aria-label={`Remove ${r.url || 'this URL'}`} onClick={() => setRows(list.filter((_, j) => j !== i))}>
                    <XIcon className="size-4" aria-hidden="true" />
                  </Button>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      {set.error ? (
        <p className="m-0 border-t border-divider px-5 py-2.5 text-[13.5px] text-destructive" role="alert">
          {errorMessage(set.error)}
        </p>
      ) : null}
      {dirty ? (
        <div className="flex items-center justify-end gap-2 border-t border-divider px-5 py-3">
          <span className="flex-1 text-[13px] text-muted-foreground">Unsaved changes</span>
          <Button variant="secondary" size="sm" onClick={() => setRows(null)}>
            Discard
          </Button>
          <Button
            size="sm"
            disabled={set.isPending}
            onClick={async () => {
              const ok = await set.mutateAsync(list.filter((r) => r.url.trim())).then(
                () => true,
                () => false,
              )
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
  const jwks = `${k.auth_url}/.well-known/jwks.json`
  const setup = `import { createAuth } from '@usefloor/floor'

const auth = createAuth({
  url: '${origin}',
  project: '${slug}',
  key: '${k.publishable_key}',
})`

  return (
    <div className="flex flex-col gap-6">
      <PageHeader title="Keys and URLs" description="What your apps need to sign people in, and where Floor may send them back to." />
      <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
        <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-5">
          <Card className="gap-0 overflow-hidden p-0" aria-labelledby="ak-apps">
            <PanelHead id="ak-apps" title="For the apps">
              <Button variant="ghost" size="sm" onClick={() => setRolling(true)}>
                <RotateCcwIcon className="size-4" aria-hidden="true" />
                Roll the publishable key
              </Button>
            </PanelHead>
            <div className="flex flex-wrap items-center gap-x-6 gap-y-2 border-b border-divider px-5 py-3.5">
              <span className="w-[150px] text-[14px] text-muted-foreground">Auth URL</span>
              <Value text={k.auth_url} label="the auth URL" />
            </div>
            <div className="flex flex-wrap items-start gap-x-6 gap-y-2 border-b border-divider px-5 py-3.5">
              <span className="w-[150px] pt-2 text-[14px] text-muted-foreground">Publishable key</span>
              <div className="flex min-w-[260px] flex-1 flex-col gap-1.5">
                <Value text={k.publishable_key} label="the publishable key" />
                <span className="text-[12.5px] text-faint">Safe in a browser or a phone app: it names the project and opens nothing by itself.</span>
              </div>
            </div>
            <div className="px-5 py-4">
              <div data-agent-secret="" className="relative rounded-lg border border-divider bg-[color-mix(in_oklab,var(--ink)_3%,var(--card))]">
                <pre className="m-0 overflow-x-auto px-4 py-3.5 pr-12 font-mono text-[12.5px] leading-relaxed text-ink">{setup}</pre>
                <span className="absolute top-1.5 right-1.5">
                  <CopyButton text={setup} label="the client setup" />
                </span>
              </div>
            </div>
          </Card>

          <RedirectUrls slug={slug} saved={k.redirect_urls} />

          <Card className="gap-0 overflow-hidden p-0" aria-labelledby="ak-servers">
            <PanelHead id="ak-servers" title="For servers" />
            <p className="m-0 px-5 py-4 text-[14px] text-muted-foreground">
              {project.name}&apos;s backend needs no key: <code className="font-mono text-[13px] text-ink">cx.user()</code> checks every token itself. Anything else
              that must check one can use the signing keys at <code className="font-mono text-[13px] break-all text-ink">{jwks}</code>.
            </p>
          </Card>
        </div>

        <aside className="flex min-w-0 flex-[1_1_260px] flex-col gap-7 text-[14px] lg:max-w-[320px] lg:border-l lg:border-divider lg:pl-8">
          <section className="flex flex-col gap-2">
            <h3 className="m-0 text-[12px] font-medium text-faint">Rolling the key</h3>
            <span className="text-[13.5px] text-muted-foreground">
              The old key stops working at once. Ship the new one in every app first, or people can&apos;t sign in until they update.
            </span>
          </section>
          <section className="flex flex-col gap-2">
            <h3 className="m-0 text-[12px] font-medium text-faint">Signing keys</h3>
            <span className="text-[13.5px] text-muted-foreground">Floor signs each token and publishes the public keys, so any server can check one without asking Floor.</span>
            <a href={jwks} target="_blank" rel="noreferrer" className="text-[13.5px] text-ink">
              Open jwks.json
            </a>
          </section>
          <section className="flex flex-col gap-2">
            <h3 className="m-0 text-[12px] font-medium text-faint">Phone apps</h3>
            <span className="text-[13.5px] text-muted-foreground">
              Add the app&apos;s own scheme as a URL, like <code className="font-mono text-[12.5px] text-ink">streetlights://auth</code>, so links in emails open it.
            </span>
          </section>
        </aside>
      </div>

      <ConfirmDialog
        open={rolling}
        onOpenChange={setRolling}
        title="Roll the publishable key?"
        description="The old key stops working at once: every app using it must get the new one before people can sign in again."
        confirmLabel="Roll the key"
        destructive
        onConfirm={() => roll.mutateAsync()}
      />
    </div>
  )
}
