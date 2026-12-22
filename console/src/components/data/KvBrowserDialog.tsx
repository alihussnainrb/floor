import { useQuery } from '@tanstack/react-query'
import { Trash2Icon } from 'lucide-react'
import { useState } from 'react'

import { LoadError } from '@/components/layout/LoadError'
import { Button } from '@/components/ui/button'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { ScrollArea } from '@/components/ui/scroll-area'
import { api, errorMessage, type KvKey } from '@/lib/api'
import { useDeleteKv, useKvKeys } from '@/lib/queries'
import { cn, formatBytes, formatWhen } from '@/lib/utils'

const TEXTUAL = /^(text\/|application\/(json|xml|javascript)|[^;]*\+json)/

function ValuePreview({ slug, entry }: { slug: string; entry: KvKey }) {
  const value = useQuery({
    queryKey: ['kv-value', slug, entry.key, entry.updated_at],
    queryFn: () => api.getKv(slug, entry.key),
    gcTime: 0,
  })
  if (value.error) return <p className="m-0 text-destructive">{errorMessage(value.error)}</p>
  if (!value.data) return <p className="m-0 text-muted-foreground">Loading…</p>
  if (!TEXTUAL.test(value.data.contentType)) {
    return (
      <p className="m-0 text-subtle">
        {formatBytes(value.data.body.byteLength)} of {value.data.contentType}. Binary values
        aren&apos;t shown here; read them with{' '}
        <span className="font-mono">floor kv get {slug} {entry.key}</span>.
      </p>
    )
  }
  let text = new TextDecoder().decode(value.data.body)
  if (value.data.contentType.includes('json')) {
    try {
      text = JSON.stringify(JSON.parse(text), null, 2)
    } catch {
      // show as stored
    }
  }
  return (
    <ScrollArea className="rounded-md border border-border bg-background [&>[data-slot=scroll-area-viewport]]:max-h-64">
      <pre className="m-0 p-3 font-mono text-[12.5px] whitespace-pre-wrap break-all text-heading">
        {text}
      </pre>
    </ScrollArea>
  )
}

/** Browse a project's keys: find them by how they start, read and delete them. Mount one per opening. */
export function KvBrowserDialog({ slug, start = '', onOpenChange }: { slug: string | null; start?: string; onOpenChange: (open: boolean) => void }) {
  const [prefix, setPrefix] = useState(start)
  const [selected, setSelected] = useState<KvKey | null>(null)
  const [confirming, setConfirming] = useState(false)
  const keys = useKvKeys(slug ?? '', prefix)
  const remove = useDeleteKv(slug ?? '')

  function close(o: boolean) {
    onOpenChange(o)
    if (!o) {
      setPrefix('')
      setSelected(null)
      setConfirming(false)
      remove.reset()
    }
  }

  async function del() {
    if (!selected) return
    await remove.mutateAsync(selected.key).catch(() => null)
    setSelected(null)
    setConfirming(false)
    void keys.refetch()
  }

  const list = keys.data?.keys ?? []
  return (
    <Dialog open={!!slug} onOpenChange={close}>
      <DialogContent className="max-w-[820px]">
        <DialogHeader>
          <DialogTitle>Keys</DialogTitle>
          <DialogDescription>
            Your backend reads one with <span className="font-mono">cx.kv_get</span>; anything else, at{' '}
            <span className="font-mono break-all">/v1/projects/{slug}/kv/&lt;key&gt;</span>.
          </DialogDescription>
        </DialogHeader>
        <label htmlFor="kv-prefix" className="sr-only">
          Key prefix
        </label>
        <Input
          id="kv-prefix"
          type="search"
          placeholder="Starts with…"
          value={prefix}
          onChange={(e) => {
            setPrefix(e.target.value)
            setSelected(null)
          }}
          className="font-mono"
        />
        <div className="grid min-h-72 grid-cols-1 gap-3 md:grid-cols-[minmax(0,5fr)_minmax(0,6fr)]">
          <ScrollArea className="rounded-md border border-border [&>[data-slot=scroll-area-viewport]]:max-h-80">
            {keys.isLoadingError ? (
              <LoadError error={keys.error} what="the keys" />
            ) : keys.isPending ? (
              <p className="m-0 p-3 text-muted-foreground">Loading keys…</p>
            ) : list.length === 0 ? (
              <p className="m-0 p-3 text-[14px] text-subtle">
                {prefix ? 'No keys with this prefix.' : 'No keys yet.'}
              </p>
            ) : (
              <ul className="m-0 list-none p-1">
                {list.map((k) => (
                  <li key={k.key}>
                    <button
                      type="button"
                      onClick={() => {
                        setSelected(k)
                        setConfirming(false)
                      }}
                      className={cn(
                        'flex w-full cursor-pointer items-center justify-between gap-3 rounded-sm px-2.5 py-2 text-left',
                        selected?.key === k.key ? 'bg-accent text-accent-foreground' : 'hover:bg-muted',
                      )}
                    >
                      <span className="truncate font-mono text-[13px]">{k.key}</span>
                      <span className="shrink-0 text-[13px] text-muted-foreground">{formatBytes(k.size)}</span>
                    </button>
                  </li>
                ))}
                {keys.data?.next ? (
                  <li className="px-2.5 py-2 text-[13px] text-muted-foreground">
                    Showing the first 200; narrow with a prefix.
                  </li>
                ) : null}
              </ul>
            )}
          </ScrollArea>
          <div className="flex min-w-0 flex-col gap-3 rounded-md border border-border p-3">
            {selected && slug ? (
              <>
                <div className="flex items-start justify-between gap-2">
                  <div className="min-w-0">
                    <div className="font-mono text-[13px] break-all text-heading">{selected.key}</div>
                    <div className="text-[13px] text-muted-foreground">
                      {selected.content_type} · {formatBytes(selected.size)} · updated{' '}
                      {formatWhen(selected.updated_at)}
                      {selected.expires_at ? ` · expires ${formatWhen(selected.expires_at)}` : ''}
                    </div>
                  </div>
                  {confirming ? (
                    <div className="flex shrink-0 gap-1.5">
                      <Button size="sm" variant="secondary" onClick={() => setConfirming(false)}>
                        Keep
                      </Button>
                      <Button size="sm" variant="danger" disabled={remove.isPending} onClick={del}>
                        Delete key
                      </Button>
                    </div>
                  ) : (
                    <Button
                      size="icon"
                      variant="ghost"
                      aria-label={`Delete ${selected.key}`}
                      onClick={() => setConfirming(true)}
                    >
                      <Trash2Icon className="size-4 text-destructive" />
                    </Button>
                  )}
                </div>
                <ValuePreview slug={slug} entry={selected} />
                {remove.error ? (
                  <p className="m-0 text-[14px] text-destructive" role="alert">
                    {errorMessage(remove.error)}
                  </p>
                ) : null}
              </>
            ) : (
              <p className="m-0 text-[14px] text-subtle">Choose a key to see its value.</p>
            )}
          </div>
        </div>
        <DialogFooter>
          <Button onClick={() => close(false)}>Done</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
