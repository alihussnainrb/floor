import { DownloadIcon, FileIcon, PlusIcon, Trash2Icon, XIcon } from 'lucide-react'
import { useState } from 'react'
import type * as React from 'react'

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
import { api, type BlobPrefix, type BlobRule, errorMessage } from '@/lib/api'
import { useBlobObjects, useDeleteBlob, useSetBlobRules } from '@/lib/queries'
import { formatBytes, formatWhen } from '@/lib/utils'

/** Browse a project's files: filter by prefix, download through a signed URL, delete. */
export function BlobBrowserDialog({
  slug,
  onOpenChange,
}: {
  slug: string | null
  onOpenChange: (open: boolean) => void
}) {
  const [prefix, setPrefix] = useState('')
  const [confirming, setConfirming] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)
  const objects = useBlobObjects(slug ?? '', prefix)
  const remove = useDeleteBlob(slug ?? '')

  function close(o: boolean) {
    onOpenChange(o)
    if (!o) {
      setPrefix('')
      setConfirming(null)
      setError(null)
    }
  }

  async function download(key: string) {
    if (!slug) return
    setError(null)
    try {
      const signed = await api.blobDownloadUrl(slug, key)
      window.open(signed.url, '_blank', 'noopener')
    } catch (e) {
      setError(errorMessage(e))
    }
  }

  async function del(key: string) {
    setError(null)
    try {
      await remove.mutateAsync(key)
      setConfirming(null)
      void objects.refetch()
    } catch (e) {
      setError(errorMessage(e))
    }
  }

  const list = objects.data?.objects ?? []
  return (
    <Dialog open={!!slug} onOpenChange={close}>
      <DialogContent className="max-w-[820px]">
        <DialogHeader>
          <DialogTitle>{slug}/ files</DialogTitle>
          <DialogDescription>
            Products upload and download through short-lived signed URLs from{' '}
            <span className="font-mono break-all">/v1/projects/{slug}/blobs</span>; the files go straight
            to storage, not through Floor.
          </DialogDescription>
        </DialogHeader>
        <label htmlFor="blob-prefix" className="sr-only">
          Path prefix
        </label>
        <Input
          id="blob-prefix"
          type="search"
          placeholder="Filter by path, e.g. photos/2026/"
          value={prefix}
          onChange={(e) => setPrefix(e.target.value)}
          className="font-mono"
        />
        {error ? (
          <p className="m-0 text-[14px] text-destructive" role="alert">
            {error}
          </p>
        ) : null}
        <ScrollArea className="min-h-48 rounded-md border border-border [&>[data-slot=scroll-area-viewport]]:max-h-96">
          {objects.isLoadingError ? (
            <LoadError error={objects.error} what="the files" />
          ) : objects.isPending ? (
            <p className="m-0 p-3 text-muted-foreground">Loading files…</p>
          ) : list.length === 0 ? (
            <p className="m-0 p-3 text-[14px] text-subtle">
              {prefix ? 'No files under this path.' : 'No files yet.'}
            </p>
          ) : (
            <ul className="m-0 list-none p-1">
              {list.map((o) => (
                <li
                  key={o.key}
                  className="flex items-center gap-3 rounded-sm px-2.5 py-1.5 hover:bg-inner"
                >
                  <FileIcon className="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
                  <span className="min-w-0 flex-1 truncate font-mono text-[13px] text-heading">{o.key}</span>
                  <span className="shrink-0 text-[13px] text-muted-foreground">
                    {formatBytes(o.size)}
                    {o.last_modified ? ` · ${formatWhen(o.last_modified)}` : ''}
                  </span>
                  {confirming === o.key ? (
                    <span className="flex shrink-0 gap-1.5">
                      <Button size="sm" variant="secondary" onClick={() => setConfirming(null)}>
                        Keep
                      </Button>
                      <Button size="sm" variant="danger" disabled={remove.isPending} onClick={() => del(o.key)}>
                        Delete
                      </Button>
                    </span>
                  ) : (
                    <span className="flex shrink-0">
                      <Button size="icon" variant="ghost" aria-label={`Download ${o.key}`} onClick={() => download(o.key)}>
                        <DownloadIcon className="size-4" />
                      </Button>
                      <Button size="icon" variant="ghost" aria-label={`Delete ${o.key}`} onClick={() => setConfirming(o.key)}>
                        <Trash2Icon className="size-4 text-destructive" />
                      </Button>
                    </span>
                  )}
                </li>
              ))}
              {objects.data?.next ? (
                <li className="px-2.5 py-2 text-[13px] text-muted-foreground">
                  Showing the first 200; narrow with a path.
                </li>
              ) : null}
            </ul>
          )}
        </ScrollArea>
        <DialogFooter>
          <Button onClick={() => close(false)}>Done</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

type Row = { prefix: string; days: string }

/** Edit a project's lifecycle rules: delete objects under a path after N days. */
export function LifecycleDialog({
  prefix,
  onOpenChange,
}: {
  prefix: BlobPrefix | null
  onOpenChange: (open: boolean) => void
}) {
  const save = useSetBlobRules()
  const [rows, setRows] = useState<Row[] | null>(null)
  const current: Row[] =
    rows ?? (prefix?.rules ?? []).map((r) => ({ prefix: r.prefix, days: String(r.delete_after_days) }))

  function close(o: boolean) {
    onOpenChange(o)
    if (!o) {
      setRows(null)
      save.reset()
    }
  }

  const problems = current.map((r) => {
    const n = Number(r.days)
    if (!Number.isInteger(n) || n < 1 || n > 3650) return 'Days must be 1-3650.'
    if (r.prefix.startsWith('/')) return "Paths don't start with /."
    return null
  })
  const dupes = new Set(current.map((r) => r.prefix)).size !== current.length

  function update(i: number, patch: Partial<Row>) {
    setRows(current.map((r, j) => (j === i ? { ...r, ...patch } : r)))
  }

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    if (!prefix || problems.some(Boolean) || dupes) return
    const rules: BlobRule[] = current.map((r) => ({ prefix: r.prefix.trim(), delete_after_days: Number(r.days) }))
    const ok = await save.mutateAsync({ slug: prefix.project, rules }).catch(() => null)
    if (ok) close(false)
  }

  return (
    <Dialog open={!!prefix} onOpenChange={close}>
      <DialogContent className="max-w-[600px]">
        <DialogHeader>
          <DialogTitle>{prefix?.project}/ lifecycle</DialogTitle>
          <DialogDescription>
            Floor deletes files under a path once they are older than its rule, checking every
            hour. Files under no rule are kept until someone deletes them.
          </DialogDescription>
        </DialogHeader>
        <form onSubmit={submit} className="flex flex-col gap-3" noValidate>
          {current.length === 0 ? (
            <p className="m-0 text-[14px] text-subtle">No rules: everything is kept.</p>
          ) : null}
          {current.map((r, i) => (
            <div key={i} className="flex flex-col gap-1">
              <div className="flex items-center gap-2">
                <span className="font-mono text-[13px] text-subtle">{prefix?.project}/</span>
                <Input
                  aria-label="Path"
                  value={r.prefix}
                  onChange={(e) => update(i, { prefix: e.target.value })}
                  placeholder="photos/"
                  className="min-w-0 flex-1 font-mono"
                />
                <span className="text-[14px] text-subtle">after</span>
                <Input
                  aria-label="Days"
                  inputMode="numeric"
                  value={r.days}
                  onChange={(e) => update(i, { days: e.target.value.replace(/\D/g, '') })}
                  className="w-20"
                />
                <span className="text-[14px] text-subtle">days</span>
                <Button
                  size="icon"
                  variant="ghost"
                  aria-label="Remove rule"
                  onClick={() => setRows(current.filter((_, j) => j !== i))}
                >
                  <XIcon className="size-4" />
                </Button>
              </div>
              {problems[i] ? <p className="m-0 text-[13px] text-destructive">{problems[i]}</p> : null}
            </div>
          ))}
          <div>
            <Button
              size="sm"
              variant="secondary"
              onClick={() => setRows([...current, { prefix: '', days: '90' }])}
            >
              <PlusIcon className="size-4" aria-hidden="true" />
              Add rule
            </Button>
          </div>
          {current.some((r) => r.prefix === '') ? (
            <p className="m-0 text-[13px] text-warning">
              A rule with an empty path covers every file in the project.
            </p>
          ) : null}
          {dupes ? <p className="m-0 text-[13px] text-destructive">Each path may have one rule.</p> : null}
          {save.error ? (
            <p className="m-0 text-[14px] text-destructive" role="alert">
              {errorMessage(save.error)}
            </p>
          ) : null}
          <DialogFooter>
            <Button variant="secondary" onClick={() => close(false)}>
              Cancel
            </Button>
            <Button type="submit" disabled={save.isPending || problems.some(Boolean) || dupes}>
              {save.isPending ? 'Saving…' : 'Save rules'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}
