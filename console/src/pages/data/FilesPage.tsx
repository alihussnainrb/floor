import { useQuery, useQueryClient, type UseQueryResult } from '@tanstack/react-query'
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
  TimerIcon,
  UploadIcon,
} from 'lucide-react'
import { useRef, useState } from 'react'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { LifecycleDialog } from '@/components/data/BlobDialogs'
import { LoadError, LoadErrorCard } from '@/components/layout/LoadError'
import { PageHeader } from '@/components/layout/PageHeader'
import { RailRow, RailSection } from '@/components/layout/Rail'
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
import { SearchInput } from '@/components/ui/search-input'
import { Skeleton, SkeletonRows } from '@/components/ui/skeleton'
import { Stat, Stats } from '@/components/ui/stats'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { api, type BlobObject, type BlobPage, type BlobPrefix, errorMessage } from '@/lib/api'
import { useBlobStore, useDeleteBlob, useProject, useScanBlobs, useSuperAdmin } from '@/lib/queries'
import { useProjectSlug } from '@/lib/scope'
import { formatAgo, formatBytes, formatWhen, plural, splitBytes } from '@/lib/utils'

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

  // Until Floor's first count, what the list itself adds up to, when it was read whole.
  const listed = summary.data && !summary.data.next ? summary.data.objects : null
  const used = splitBytes(mine?.bytes ?? listed?.reduce((n, o) => n + o.size, 0))
  const count = mine?.objects ?? listed?.length
  const named = list.filter((f) => f.name)
  // Storage lists by name, so the newest is only known when the whole list was read.
  const newest = listed ? listed.reduce<BlobObject | null>((a, o) => (o.last_modified && (!a || o.last_modified > a.last_modified!) ? o : a), null) : null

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

        {store.isLoadingError ? (
          <LoadErrorCard error={store.error} what="the files" />
        ) : !s ? (
          <Skeleton className="h-24 rounded-xl" />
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

            <Stats label="Storage numbers">
              <Stat label="Used" value={used.value} unit={used.unit} foot={`On ${s.provider ?? 'storage'}`} />
              <Stat
                label="Files"
                value={count === undefined ? '—' : count.toLocaleString('en-GB')}
                foot={summary.data ? `In ${plural(named.length, 'folder')}` : 'Counting folders…'}
              />
              {named.length ? <Stat label="Biggest folder" value={`${named[0].name}/`} foot={formatBytes(named[0].bytes)} /> : null}
              {newest?.last_modified ? <Stat label="Last upload" value={formatAgo(newest.last_modified)} foot={newest.key.split('/').pop()} /> : null}
            </Stats>

            {ready ? <Browser slug={slug} path={path} onPath={setPath} summary={summary} folders={named} keptFor={(f) => keptFor(mine, f)} /> : null}
          </>
        )}
      </div>

      <aside aria-label="About these files" className="rail">
        <RailSection title="Lifecycle rules">
          {mine?.rules.length ? (
            <ul className="m-0 flex list-none flex-col gap-3 p-0">
              {mine.rules.map((r) => (
                <li key={r.prefix} className="flex items-start gap-3">
                  <TimerIcon className="mt-0.5 size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
                  <div className="min-w-0">
                    <div className="font-mono text-[13px] text-heading">{r.prefix || 'Everything'}</div>
                    <div className="text-[13px] text-muted-foreground">Deleted {plural(r.delete_after_days, 'day')} after upload</div>
                  </div>
                </li>
              ))}
            </ul>
          ) : store.isPending ? (
            <Skeleton className="my-1.5 h-3 w-40" />
          ) : store.isLoadingError ? (
            <p className="m-0 text-muted-foreground">Couldn&apos;t load them.</p>
          ) : (
            <p className="m-0 text-muted-foreground">No rules, so every file is kept until someone deletes it.</p>
          )}
          {mine ? (
            <Button size="sm" variant="secondary" className="mt-3" onClick={() => setRules(mine)}>
              <PlusIcon aria-hidden="true" />
              {mine.rules.length ? 'Change rules' : 'Add a rule'}
            </Button>
          ) : null}
        </RailSection>

        <RailSection title="Signed links">
          <dl className="m-0">
            <RailRow label="Upload links">Last 15 min</RailRow>
            <RailRow label="Download links">Last 1 h</RailRow>
            <RailRow label="Made by">Your backend, or this page</RailRow>
          </dl>
        </RailSection>

        {s?.backed_up_at ? (
          <RailSection title="Backup">
            <p className="m-0 text-muted-foreground">
              Every hour, new files are also copied off this server, encrypted. Everything from before{' '}
              {formatWhen(s.backed_up_at)} is there.
            </p>
          </RailSection>
        ) : null}

        <RailSection title="Counting">
          <p className="m-0 text-muted-foreground">
            Floor counts usage every 15 minutes.{' '}
            {s?.scanned_at ? `Last count ${formatWhen(s.scanned_at)}.` : s ? "It hasn't counted yet." : null}
          </p>
          {canCount && s?.configured ? (
            <Button size="sm" variant="secondary" className="mt-3" disabled={scan.isPending || !s.reachable} onClick={() => scan.mutate()}>
              <RefreshCwIcon className={scan.isPending ? 'animate-spin' : ''} aria-hidden="true" />
              Count now
            </Button>
          ) : null}
          {scan.error ? <p className="m-0 mt-2 text-[13px] text-destructive">{errorMessage(scan.error)}</p> : null}
        </RailSection>
      </aside>

      <LifecycleDialog prefix={rules} onOpenChange={(o) => !o && setRules(null)} />
    </div>
  )
}

/** The folders at the top; inside one, its files a page at a time. Storage lists keys A to Z. */
function Browser({
  slug,
  path,
  onPath,
  summary,
  folders,
  keptFor,
}: {
  slug: string
  path: string[]
  onPath: (p: string[]) => void
  summary: UseQueryResult<BlobPage>
  folders: Folder[]
  keptFor: (folder: string) => number | null
}) {
  const [find, setFind] = useState('')
  const [cursors, setCursors] = useState<(string | undefined)[]>([undefined])
  const [deleting, setDeleting] = useState<string | null>(null)
  const [note, setNote] = useState<{ ok: boolean; text: string } | null>(null)
  const remove = useDeleteBlob(slug)
  const top = !path.length && !find
  const base = path.length ? `${path.join('/')}/` : ''
  const after = cursors[cursors.length - 1]
  const page = useQuery({
    queryKey: ['blobs', slug, 'browse', base + find, after],
    queryFn: () => api.listBlobs(slug, { prefix: base + find, after, limit: PAGE }),
    enabled: !!slug && !top,
    placeholderData: (prev) => prev,
  })
  const shown = top ? summary : page
  // At the top, folders are rows of their own; what's left is the files in none.
  const objects = top ? (summary.data?.objects ?? []).filter((o) => !o.key.includes('/')) : (page.data?.objects ?? [])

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
      <div className="flex flex-wrap items-center justify-between gap-3 border-b border-divider px-4 py-2.5">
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
        <SearchInput
          aria-label="Find a file"
          placeholder={path.length ? `Starts with, in ${path[path.length - 1]}/` : 'Starts with, like exports/2026'}
          value={find}
          onChange={(e) => {
            setFind(e.target.value)
            setCursors([undefined])
          }}
        />
      </div>
      {note ? (
        <p role="status" className={`m-0 border-b border-divider px-4 py-2.5 text-[13.5px] ${note.ok ? 'text-muted-foreground' : 'text-destructive'}`}>
          {note.text}
        </p>
      ) : null}
      {top && folders.length ? <FolderTable folders={folders} keptFor={keptFor} onOpen={(f) => go([f])} /> : null}
      {shown.isPending ? (
        <SkeletonRows rows={6} />
      ) : shown.isLoadingError ? (
        <LoadError error={shown.error} what="the files" />
      ) : objects.length === 0 ? (
        top && folders.length ? null : (
          <p className="m-0 px-4 py-4 text-[14px] text-subtle">
            {find ? (
              `No files start with "${find}" here.`
            ) : top ? (
              <>
                No files yet. Upload one here, or have your backend hand a device an upload link with{' '}
                <span className="font-mono text-[13px]">cx.upload_url</span>.
              </>
            ) : (
              'No files in this folder.'
            )}
          </p>
        )
      ) : (
        <Table stackBelow={600} stack="lines" className="text-[14px]">
          <TableHeader>
            <tr>
              <TableHead>Name</TableHead>
              <TableHead className="text-right">Size</TableHead>
              <TableHead>Type</TableHead>
              <TableHead>Uploaded</TableHead>
              <TableHead>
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
                  <TableCell className="w-full max-w-0">
                    <span className="flex min-w-0 items-center gap-2.5">
                      <TypeIcon name={name} />
                      <span className="truncate font-mono" title={rel}>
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
                        <DropdownMenuItem tone="danger" onSelect={() => setDeleting(o.key)}>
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
      {top && summary.data?.next ? (
        <p className="m-0 border-t border-divider px-4 py-3 text-[13px] text-subtle">
          Folders are split from the first {SUMMARY.toLocaleString('en-GB')} files. The numbers above count them all.
        </p>
      ) : null}
      {!top && (cursors.length > 1 || page.data?.next) ? (
      <div className="flex flex-wrap items-center justify-between gap-3 border-t border-divider px-4 py-2.5">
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
      ) : null}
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

/** The folders at the top of a project's storage, biggest first. */
function FolderTable({ folders, keptFor, onOpen }: { folders: Folder[]; keptFor: (folder: string) => number | null; onOpen: (name: string) => void }) {
  return (
    <Table stackBelow={560} stack="lines" className="text-[14px]">
      <TableHeader>
        <tr>
          <TableHead>Folder</TableHead>
          <TableHead className="text-right">Files</TableHead>
          <TableHead className="text-right">Size</TableHead>
          <TableHead className="text-right">Deleted after</TableHead>
        </tr>
      </TableHeader>
      <TableBody>
        {folders.map((f) => {
          const days = keptFor(f.name)
          return (
            <TableRow key={f.name} className="cursor-pointer" onClick={() => onOpen(f.name)}>
              <TableCell>
                <button type="button" className="flex cursor-pointer items-center gap-2.5 font-mono text-[13px] text-heading">
                  <FolderIcon className="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
                  {f.name}/
                </button>
              </TableCell>
              <TableCell data-suffix={f.files === 1 ? 'file' : 'files'} className="text-right tabular-nums">
                {f.files.toLocaleString('en-GB')}
              </TableCell>
              <TableCell className="text-right tabular-nums">{formatBytes(f.bytes)}</TableCell>
              <TableCell className={days === null ? 'text-right text-muted-foreground' : 'text-right'}>{days === null ? 'Kept' : plural(days, 'day')}</TableCell>
            </TableRow>
          )
        })}
      </TableBody>
    </Table>
  )
}
