import { useQuery, useQueryClient } from '@tanstack/react-query'
import {
  EllipsisIcon,
  FileIcon,
  FileImageIcon,
  FileTextIcon,
  FolderIcon,
  HardDriveIcon,
  LinkIcon,
  PlusIcon,
  RefreshCwIcon,
  SearchIcon,
  TimerIcon,
  UploadIcon,
} from 'lucide-react'
import { useRef, useState } from 'react'
import type * as React from 'react'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { LifecycleDialog } from '@/components/data/BlobDialogs'
import { PageHeader } from '@/components/layout/PageHeader'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { Input } from '@/components/ui/input'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { api, type BlobObject, type BlobPrefix, errorMessage } from '@/lib/api'
import { useBlobStore, useDeleteBlob, useProject, useScanBlobs, useSuperAdmin } from '@/lib/queries'
import { useProjectSlug } from '@/lib/scope'
import { formatAgo, formatBytes, formatWhen } from '@/lib/utils'

const PAGE = 25
/** How many files the folder summary reads; past this it says the split is partial. */
const SUMMARY = 1000

const TYPES: Record<string, string> = {
  jpg: 'image/jpeg',
  jpeg: 'image/jpeg',
  png: 'image/png',
  webp: 'image/webp',
  gif: 'image/gif',
  mp4: 'video/mp4',
  csv: 'text/csv',
  json: 'application/json',
  txt: 'text/plain',
  pdf: 'application/pdf',
  bin: 'firmware',
  tflite: 'model',
  onnx: 'model',
  zip: 'application/zip',
  gz: 'application/gzip',
}

function typeOf(key: string) {
  const ext = key.includes('.') ? key.split('.').pop()!.toLowerCase() : ''
  return TYPES[ext] ?? (ext ? ext : '—')
}

function TypeIcon({ name }: { name: string }) {
  const t = typeOf(name)
  const Icon = t.startsWith('image/') ? FileImageIcon : t.startsWith('text/') || t === 'application/pdf' ? FileTextIcon : FileIcon
  return <Icon className="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
}

/** The days a rule keeps files under `folder/`, or null when nothing deletes them. */
function keptFor(p: BlobPrefix | undefined, folder: string) {
  const path = folder ? `${folder}/` : ''
  const hit = (p?.rules ?? [])
    .filter((r) => r.prefix === '' || path.startsWith(r.prefix) || r.prefix.startsWith(path))
    .sort((a, b) => b.prefix.length - a.prefix.length)[0]
  return hit ? hit.delete_after_days : null
}

type Folder = { name: string; files: number; bytes: number }

function folders(objects: BlobObject[]): Folder[] {
  const by = new Map<string, Folder>()
  for (const o of objects) {
    const name = o.key.includes('/') ? o.key.slice(0, o.key.indexOf('/')) : ''
    const f = by.get(name) ?? { name, files: 0, bytes: 0 }
    f.files += 1
    f.bytes += o.size
    by.set(name, f)
  }
  return [...by.values()].sort((a, b) => b.bytes - a.bytes)
}

function splitBytes(n: number) {
  const [value, unit] = formatBytes(n).split(' ')
  return { value, unit }
}

/** A project's files: usage, folders, a file browser, and lifecycle rules. */
export function ProjectFiles() {
  const slug = useProjectSlug() ?? ''
  const project = useProject(slug).data
  const store = useBlobStore()
  const scan = useScanBlobs()
  const canCount = useSuperAdmin() === true
  const qc = useQueryClient()
  const s = store.data
  const mine = s?.prefixes.find((p) => p.project === slug)
  const ready = !!s?.configured && !!s.reachable

  const summary = useQuery({
    queryKey: ['blobs', slug, 'summary'],
    queryFn: () => api.listBlobs(slug, { limit: SUMMARY }),
    enabled: !!slug && ready,
  })
  const list = folders(summary.data?.objects ?? [])

  const [path, setPath] = useState<string[]>([])
  const [rules, setRules] = useState<BlobPrefix | null>(null)
  const [uploadError, setUploadError] = useState<string | null>(null)
  const [uploading, setUploading] = useState<string | null>(null)
  const fileInput = useRef<HTMLInputElement>(null)

  async function upload(file: File) {
    setUploadError(null)
    setUploading(file.name)
    const key = [...path, file.name].join('/')
    try {
      const signed = await api.blobUploadUrl(slug, {
        key,
        size: file.size,
        content_type: file.type || undefined,
      })
      const res = await fetch(signed.url, { method: signed.method || 'PUT', headers: signed.headers, body: file })
      if (!res.ok) throw new Error(`Storage refused the upload (${res.status}).`)
      await qc.invalidateQueries({ queryKey: ['blobs'] })
    } catch (e) {
      setUploadError(e instanceof TypeError ? "The browser couldn't reach storage. Check the bucket allows this console's origin (CORS)." : errorMessage(e))
    } finally {
      setUploading(null)
    }
  }

  const used = splitBytes(mine?.bytes ?? 0)
  const tiles = [
    { label: 'Used', value: mine?.bytes == null ? '—' : used.value, unit: mine?.bytes == null ? '' : used.unit, note: `In ${slug}/ on ${s?.provider ?? 'storage'}` },
    {
      label: 'Files',
      value: mine?.objects == null ? '—' : mine.objects.toLocaleString('en-GB'),
      note: summary.data ? `In ${list.filter((f) => f.name).length} folder${list.filter((f) => f.name).length === 1 ? '' : 's'}` : 'Counting folders…',
    },
    {
      label: 'Lifecycle rules',
      value: String(mine?.rules.length ?? 0),
      note: mine?.rules.length ? 'Old files are deleted on their own' : 'Everything is kept forever',
    },
    {
      label: 'Last counted',
      value: s?.scanned_at ? formatAgo(s.scanned_at, true) : 'Not yet',
      note: 'Floor counts every 15 minutes',
    },
  ]

  return (
    <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
      <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-5">
        <PageHeader
          title="Files"
          description={
            <>
              Blob storage for {project?.name ?? 'this project'}. Your backend hands out signed links with{' '}
              <span className="font-mono text-[13px]">cx.upload_url</span> and <span className="font-mono text-[13px]">cx.download_url</span>.
            </>
          }
          actions={
            ready ? (
              <>
                <input
                  ref={fileInput}
                  type="file"
                  className="sr-only"
                  tabIndex={-1}
                  aria-hidden="true"
                  onChange={(e) => {
                    const f = e.target.files?.[0]
                    e.target.value = ''
                    if (f) void upload(f)
                  }}
                />
                <Button onClick={() => fileInput.current?.click()} disabled={!!uploading}>
                  <UploadIcon aria-hidden="true" />
                  {uploading ? 'Uploading…' : path.length ? `Upload to ${path.join('/')}/` : 'Upload'}
                </Button>
              </>
            ) : null
          }
        />

        {store.error ? (
          <Alert tone="danger">{errorMessage(store.error)}</Alert>
        ) : !s ? (
          <div className="h-24 animate-pulse rounded-xl bg-muted" />
        ) : !s.configured ? (
          <Card className="flex-row items-start gap-4 p-5">
            <span className="grid size-9 shrink-0 place-items-center rounded-lg border border-border bg-inner">
              <HardDriveIcon className="size-[18px] text-muted-foreground" aria-hidden="true" />
            </span>
            <div className="flex flex-col gap-1">
              <h2 className="m-0 text-[15px] font-medium text-heading">Floor has no file storage yet</h2>
              <p className="m-0 max-w-[620px] text-[14px] text-muted-foreground">
                Add a <span className="font-mono text-[13px]">[data.blob]</span> section to floord&apos;s config (R2, Garage or any
                S3-compatible store). Then every project gets its own folder here.
              </p>
            </div>
          </Card>
        ) : (
          <>
            {!s.reachable ? <Alert tone="danger">{`Floor can't reach the bucket at ${s.endpoint}${s.error ? `: ${s.error}` : '.'}`}</Alert> : null}
            {uploadError ? <Alert tone="danger">{uploadError}</Alert> : null}

            <section aria-label="Storage numbers" className="grid grid-cols-[repeat(auto-fit,minmax(150px,1fr))] overflow-hidden rounded-xl border border-border">
              {tiles.map((t) => (
                <div key={t.label} className="flex flex-col gap-1.5 border-divider px-5 pt-3.5 pb-3 [&:not(:last-child)]:border-r">
                  <div className="text-[12.5px] text-muted-foreground">{t.label}</div>
                  <div className="text-[22px] leading-tight font-semibold tracking-[-0.02em] text-ink tabular-nums">
                    {t.value}
                    {t.unit ? <span className="ml-1 text-[13px] font-normal tracking-normal text-faint">{t.unit}</span> : null}
                  </div>
                  <div className="text-[12.5px] text-faint">{t.note}</div>
                </div>
              ))}
            </section>

            {ready ? (
              <>
                <Card aria-labelledby="files-folders" className="gap-0 overflow-hidden p-0">
                  <div className="border-b border-divider px-5 py-3.5">
                    <h2 id="files-folders" className="m-0 text-[15px] font-medium text-heading">
                      Folders
                    </h2>
                  </div>
                  {summary.isPending ? (
                    <div className="m-5 h-16 animate-pulse rounded-md bg-muted" />
                  ) : summary.error ? (
                    <p className="m-0 px-5 py-4 text-destructive">{errorMessage(summary.error)}</p>
                  ) : list.length === 0 ? (
                    <p className="m-0 px-5 py-4 text-[14px] text-subtle">
                      No files yet. Upload one here, or have your backend hand a device an upload link with{' '}
                      <span className="font-mono text-[13px]">cx.upload_url</span>.
                    </p>
                  ) : (
                    <Table stackBelow={640} className="text-[14px]">
                      <TableHeader>
                        <tr>
                          <TableHead className="pl-5">Folder</TableHead>
                          <TableHead className="text-right">Files</TableHead>
                          <TableHead className="text-right">Size</TableHead>
                          <TableHead>Deleted after</TableHead>
                          <TableHead className="pr-5">
                            <span className="sr-only">Open</span>
                          </TableHead>
                        </tr>
                      </TableHeader>
                      <TableBody>
                        {list.map((f) => {
                          const days = keptFor(mine, f.name)
                          return (
                            <TableRow key={f.name || '.'} className="cursor-pointer" onClick={() => setPath(f.name ? [f.name] : [])}>
                              <TableCell className="pl-5">
                                <span className="flex items-center gap-2.5">
                                  <FolderIcon className="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
                                  {f.name ? <span className="font-mono text-heading">{f.name}/</span> : <span className="text-muted-foreground">Not in a folder</span>}
                                </span>
                              </TableCell>
                              <TableCell className="text-right tabular-nums">{f.files.toLocaleString('en-GB')}</TableCell>
                              <TableCell className="text-right tabular-nums">{formatBytes(f.bytes)}</TableCell>
                              <TableCell className={days === null ? 'text-muted-foreground' : ''}>{days === null ? 'Kept forever' : `${days} days`}</TableCell>
                              <TableCell className="pr-5 text-right">
                                <Button
                                  size="sm"
                                  variant="ghost"
                                  onClick={(e) => {
                                    e.stopPropagation()
                                    setPath(f.name ? [f.name] : [])
                                  }}
                                >
                                  Open
                                </Button>
                              </TableCell>
                            </TableRow>
                          )
                        })}
                      </TableBody>
                    </Table>
                  )}
                  {summary.data?.next ? (
                    <p className="m-0 border-t border-divider px-5 py-3 text-[13px] text-subtle">
                      Folders are split from the first {SUMMARY.toLocaleString('en-GB')} files. The numbers above count them all.
                    </p>
                  ) : null}
                </Card>

                <Browser slug={slug} path={path} onPath={setPath} />
              </>
            ) : null}
          </>
        )}
      </div>

      <aside className="flex min-w-0 flex-[1_1_260px] flex-col gap-7 text-[14px] lg:max-w-[320px] lg:border-l lg:border-divider lg:pl-8">
        <section className="flex flex-col gap-3">
          <h2 className="m-0 text-[12px] font-medium text-faint">Lifecycle rules</h2>
          {mine?.rules.length ? (
            <ul className="m-0 flex list-none flex-col gap-3 p-0">
              {mine.rules.map((r) => (
                <li key={r.prefix} className="flex items-start gap-3">
                  <TimerIcon className="mt-0.5 size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
                  <div className="min-w-0">
                    <div className="font-mono text-[13px] text-heading">{r.prefix || 'Everything'}</div>
                    <div className="text-[13px] text-muted-foreground">Deleted {r.delete_after_days} days after upload</div>
                  </div>
                </li>
              ))}
            </ul>
          ) : (
            <p className="m-0 text-muted-foreground">No rules, so every file is kept until someone deletes it.</p>
          )}
          {mine ? (
            <div>
              <Button size="sm" variant="secondary" onClick={() => setRules(mine)}>
                <PlusIcon aria-hidden="true" />
                {mine.rules.length ? 'Change rules' : 'Add a rule'}
              </Button>
            </div>
          ) : null}
        </section>

        <section className="flex flex-col gap-1">
          <h2 className="m-0 mb-1 text-[12px] font-medium text-faint">Signed links</h2>
          <dl className="m-0">
            <RailRow label="Upload links">Last 15 min</RailRow>
            <RailRow label="Download links">Last 1 h</RailRow>
            <RailRow label="Made by">Your backend, or this page</RailRow>
          </dl>
        </section>

        <section className="flex flex-col gap-2">
          <h2 className="m-0 text-[12px] font-medium text-faint">Counting</h2>
          <p className="m-0 text-muted-foreground">
            Floor counts usage every 15 minutes.{' '}
            {s?.scanned_at ? `Last count ${formatWhen(s.scanned_at)}.` : "It hasn't counted yet."}
          </p>
          {canCount && s?.configured ? (
            <div>
              <Button size="sm" variant="secondary" disabled={scan.isPending || !s.reachable} onClick={() => scan.mutate()}>
                <RefreshCwIcon className={scan.isPending ? 'animate-spin' : ''} aria-hidden="true" />
                Count now
              </Button>
            </div>
          ) : null}
          {scan.error ? <p className="m-0 text-[13px] text-destructive">{errorMessage(scan.error)}</p> : null}
        </section>
      </aside>

      <LifecycleDialog prefix={rules} onOpenChange={(o) => !o && setRules(null)} />
    </div>
  )
}

function RailRow({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <div className="flex min-h-8 items-baseline gap-3 py-1">
      <dt className="w-[112px] shrink-0 text-muted-foreground">{label}</dt>
      <dd className="m-0 min-w-0 text-foreground">{children}</dd>
    </div>
  )
}

/** One folder's files, a page at a time. Storage lists keys A to Z. */
function Browser({ slug, path, onPath }: { slug: string; path: string[]; onPath: (p: string[]) => void }) {
  const [find, setFind] = useState('')
  const [cursors, setCursors] = useState<(string | undefined)[]>([undefined])
  const [deleting, setDeleting] = useState<string | null>(null)
  const [note, setNote] = useState<{ ok: boolean; text: string } | null>(null)
  const remove = useDeleteBlob(slug)
  const base = path.length ? `${path.join('/')}/` : ''
  const after = cursors[cursors.length - 1]
  const page = useQuery({
    queryKey: ['blobs', slug, 'browse', base + find, after],
    queryFn: () => api.listBlobs(slug, { prefix: base + find, after, limit: PAGE }),
    enabled: !!slug,
    placeholderData: (prev) => prev,
  })
  const objects = page.data?.objects ?? []

  function go(p: string[]) {
    setCursors([undefined])
    setFind('')
    onPath(p)
  }

  async function signed(key: string, open: boolean) {
    setNote(null)
    try {
      const s = await api.blobDownloadUrl(slug, key)
      if (open) window.open(s.url, '_blank', 'noopener')
      else {
        await navigator.clipboard.writeText(s.url)
        setNote({ ok: true, text: `Copied a download link for ${key.split('/').pop()}. It works for 1 hour.` })
      }
    } catch (e) {
      setNote({ ok: false, text: errorMessage(e) })
    }
  }

  return (
    <Card aria-label="Files in this folder" className="gap-0 overflow-hidden p-0">
      <div className="flex flex-wrap items-center justify-between gap-3 border-b border-divider px-5 py-2.5">
        <nav aria-label="Folder" className="flex min-w-0 flex-wrap items-center gap-1.5 font-mono text-[13.5px]">
          <button type="button" className="text-muted-foreground hover:text-ink" onClick={() => go([])}>
            {slug}
          </button>
          {path.map((seg, i) => (
            <span key={i} className="flex items-center gap-1.5">
              <span className="text-faint">/</span>
              <button
                type="button"
                className={i === path.length - 1 ? 'text-heading' : 'text-muted-foreground hover:text-ink'}
                onClick={() => go(path.slice(0, i + 1))}
              >
                {seg}
              </button>
            </span>
          ))}
          <span className="text-faint">/</span>
        </nav>
        <label className="relative w-full max-w-[280px]">
          <span className="sr-only">Find a file</span>
          <SearchIcon className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-muted-foreground" aria-hidden="true" />
          <Input
            type="search"
            placeholder="Find a file by its start"
            value={find}
            onChange={(e) => {
              setFind(e.target.value)
              setCursors([undefined])
            }}
            className="h-9 rounded-full pl-9"
          />
        </label>
      </div>
      {note ? (
        <p role="status" className={`m-0 border-b border-divider px-5 py-2.5 text-[13.5px] ${note.ok ? 'text-muted-foreground' : 'text-destructive'}`}>
          {note.text}
        </p>
      ) : null}
      {page.isPending ? (
        <div className="m-5 h-24 animate-pulse rounded-md bg-muted" />
      ) : page.error ? (
        <p className="m-0 px-5 py-4 text-destructive">{errorMessage(page.error)}</p>
      ) : objects.length === 0 ? (
        <p className="m-0 px-5 py-4 text-[14px] text-subtle">{find ? `No files start with "${find}" here.` : 'No files in this folder.'}</p>
      ) : (
        <Table stackBelow={640} className="text-[14px]">
          <TableHeader>
            <tr>
              <TableHead className="pl-5">Name</TableHead>
              <TableHead className="text-right">Size</TableHead>
              <TableHead>Type</TableHead>
              <TableHead>Uploaded</TableHead>
              <TableHead className="pr-5">
                <span className="sr-only">Actions</span>
              </TableHead>
            </tr>
          </TableHeader>
          <TableBody>
            {objects.map((o) => {
              const rel = o.key.slice(base.length)
              const sub = rel.includes('/') ? rel.slice(0, rel.lastIndexOf('/') + 1) : ''
              const name = rel.slice(sub.length)
              return (
                <TableRow key={o.key}>
                  <TableCell className="w-full pl-5">
                    <span className="flex min-w-0 items-center gap-2.5">
                      <TypeIcon name={name} />
                      <span className="truncate font-mono">
                        {sub ? (
                          <button
                            type="button"
                            className="text-muted-foreground hover:text-ink"
                            onClick={() => go([...path, ...sub.slice(0, -1).split('/')])}
                          >
                            {sub}
                          </button>
                        ) : null}
                        <span className="text-heading">{name}</span>
                      </span>
                    </span>
                  </TableCell>
                  <TableCell className="text-right whitespace-nowrap tabular-nums">{formatBytes(o.size)}</TableCell>
                  <TableCell className="whitespace-nowrap text-muted-foreground">{typeOf(name)}</TableCell>
                  <TableCell className="whitespace-nowrap text-muted-foreground">{o.last_modified ? formatWhen(o.last_modified) : '—'}</TableCell>
                  <TableCell data-actions className="w-24 py-1.5 pr-4 text-right whitespace-nowrap">
                    <Button variant="ghost" size="icon" aria-label={`Copy a download link for ${o.key}`} onClick={() => void signed(o.key, false)}>
                      <LinkIcon className="size-4" />
                    </Button>
                    <DropdownMenu>
                      <DropdownMenuTrigger asChild>
                        <Button variant="ghost" size="icon" aria-label={`Actions for ${o.key}`}>
                          <EllipsisIcon className="size-[18px]" />
                        </Button>
                      </DropdownMenuTrigger>
                      <DropdownMenuContent align="end">
                        <DropdownMenuItem onSelect={() => void signed(o.key, true)}>Download</DropdownMenuItem>
                        <DropdownMenuItem onSelect={() => void navigator.clipboard.writeText(o.key)}>Copy key</DropdownMenuItem>
                        <DropdownMenuSeparator />
                        <DropdownMenuItem className="text-destructive" onSelect={() => setDeleting(o.key)}>
                          Delete…
                        </DropdownMenuItem>
                      </DropdownMenuContent>
                    </DropdownMenu>
                  </TableCell>
                </TableRow>
              )
            })}
          </TableBody>
        </Table>
      )}
      <div className="flex flex-wrap items-center justify-between gap-3 border-t border-divider px-5 py-2.5">
        <span className="text-[13px] text-muted-foreground">
          {objects.length ? `${(cursors.length - 1) * PAGE + 1}–${(cursors.length - 1) * PAGE + objects.length}` : '0'} · A to Z by name
        </span>
        <div className="flex gap-2">
          <Button size="sm" variant="secondary" disabled={cursors.length === 1} onClick={() => setCursors(cursors.slice(0, -1))}>
            Previous
          </Button>
          <Button
            size="sm"
            variant="secondary"
            disabled={!page.data?.next}
            onClick={() => page.data?.next && setCursors([...cursors, page.data.next])}
          >
            Next
          </Button>
        </div>
      </div>
      <ConfirmDialog
        open={!!deleting}
        onOpenChange={(o) => !o && setDeleting(null)}
        title="Delete this file?"
        description={
          <>
            <span className="font-mono">{deleting}</span> is deleted from storage for good. Links already handed out stop working.
          </>
        }
        confirmLabel="Delete file"
        destructive
        onConfirm={async () => {
          if (deleting) await remove.mutateAsync(deleting)
          setDeleting(null)
        }}
      />
    </Card>
  )
}
