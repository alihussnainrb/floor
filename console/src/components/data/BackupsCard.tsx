import { useState } from 'react'

import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { errorMessage } from '@/lib/api'
import type { FilesBackup } from '@/lib/api'
import { useBackups, useStartBackup } from '@/lib/queries'
import { formatBytes, formatDateTime, formatWhen } from '@/lib/utils'

function Row({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <>
      <dt className="text-muted-foreground">{label}</dt>
      <dd className="m-0 min-w-0">{children}</dd>
    </>
  )
}

function daysSince(iso: string) {
  return Math.max(0, Math.round((Date.now() - new Date(iso).getTime()) / 86_400_000))
}

const STEPS: { title: string; code?: string; body?: string }[] = [
  {
    title: 'Install Floor on a new server',
    body: 'With the same hostname. Have the recovery password at hand (or what sudo floor-backups recovery printed), and a key to the bucket.',
  },
  {
    title: 'Restore the databases and files',
    body: 'It asks for the key and the recovery password, then puts back the newest backup, every change after it, and the projects’ files if they were copied. Add --time "…" to stop at an earlier point.',
    code: 'sudo floor-backups restore --bucket NAME --region REGION',
  },
  {
    title: 'Move traffic',
    body: 'Point the DNS records for Floor and the product hostnames at the new server, and turn the old one off. Devices reconnect on their own.',
  },
  {
    title: 'Put back what isn’t in the backups',
    body: 'The other settings in /etc/floor, such as the email server and AI keys. Deploy apps again: their builds aren’t in the backups.',
  },
]

function RestoreDialog({ open, onOpenChange }: { open: boolean; onOpenChange: (open: boolean) => void }) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-[640px]">
        <DialogHeader>
          <DialogTitle>Restore to a new server</DialogTitle>
          <DialogDescription>
            Floor can&apos;t create servers, so a restore is run where the new server is. The full
            runbook is docs/backups.md; these are the steps.
          </DialogDescription>
        </DialogHeader>
        <ol className="m-0 flex list-none flex-col gap-3.5 p-0">
          {STEPS.map((s, i) => (
            <li key={s.title} className="flex gap-3">
              <span className="flex size-6 shrink-0 items-center justify-center rounded-full bg-accent text-[13px] font-medium text-accent-foreground">
                {i + 1}
              </span>
              <div className="min-w-0 flex-1">
                <div className="font-medium text-heading">{s.title}</div>
                {s.body ? <p className="m-0 text-[14px] text-subtle">{s.body}</p> : null}
                {s.code ? (
                  <pre className="m-0 mt-1.5 rounded-md whitespace-pre-wrap break-all border border-border bg-background px-3 py-2 font-mono text-[12px] text-heading">
                    {s.code}
                  </pre>
                ) : null}
              </div>
            </li>
          ))}
        </ol>
        <DialogFooter>
          <Button onClick={() => onOpenChange(false)}>Done</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

/** How the hourly copy of the projects' files stands. */
function Files({ files: f }: { files: FilesBackup | null }) {
  if (!f) return <span className="text-warning">Not copied: they are only where Floor keeps them</span>
  const size = f.files !== null && f.bytes !== null ? ` · ${f.files.toLocaleString()} files, ${formatBytes(f.bytes)}` : ''
  if (!f.complete_at && !f.error) {
    return (
      <span className="font-medium text-accent-foreground">
        {f.running_since ? `First copy running since ${formatWhen(f.running_since)}` : 'First copy starts in a few minutes'}
        {f.copied ? ` · ${f.copied.toLocaleString()} copied` : ''}
      </span>
    )
  }
  return (
    <>
      {f.complete_at ? `Copied off the server · last ${formatWhen(f.complete_at)}${size}` : 'No complete copy yet'}
      {f.error ? <span className="block text-destructive">{f.error}</span> : null}
    </>
  )
}

/** The server's backups: newest backup, WAL shipping, restore window, last drill. */
export function BackupsCard() {
  const status = useBackups()
  const start = useStartBackup()
  const [restoring, setRestoring] = useState(false)
  const s = status.data
  const newest = s?.backups[0]
  const lastFull = s?.backups.find((b) => b.kind === 'full')
  const drill = s?.drills[0]
  const wal = s?.archiving

  return (
    <Card aria-labelledby="db-backup" className="flex-[1_1_360px] gap-2.5 px-4 py-4">
      <h2 id="db-backup" className="m-0 text-base font-medium text-heading">
        Backups
      </h2>
      {status.error ? (
        <p className="m-0 text-destructive">{errorMessage(status.error)}</p>
      ) : !s ? (
        <p className="m-0 text-muted-foreground">Loading backups…</p>
      ) : !s.configured ? (
        <p className="m-0 text-[14px] text-subtle">
          Backups are off: add a <span className="font-mono">[data.backups]</span> section to
          floord&apos;s config and start Postgres with WAL archiving (docs/backups.md).
        </p>
      ) : (
        <>
          {s.error && !(s.ok && s.error === 'no backups yet') ? (
            <p className="m-0 rounded-md bg-destructive-bg px-3 py-2 text-[14px] text-destructive">{s.error}</p>
          ) : null}
          {s.off_server === false ? (
            <p className="m-0 rounded-md bg-warning-bg px-3 py-2 text-[14px] text-warning">
              These backups are on the same server as the data, so losing its disk loses both. Move
              them to S3: run <span className="font-mono">sudo floor-backups s3</span> on the server.
            </p>
          ) : null}
          <dl className="m-0 grid grid-cols-[150px_1fr] gap-x-3 gap-y-2 text-[14px]">
            <Row label="Last full backup">
              {lastFull ? (
                <>
                  {formatWhen(lastFull.finished_at)} · {formatBytes(lastFull.stored_bytes)} stored
                </>
              ) : (
                <span className="text-muted-foreground">None yet</span>
              )}
            </Row>
            {newest && newest !== lastFull ? (
              <Row label="Latest backup">
                {formatWhen(newest.finished_at)} · {newest.kind} · {formatBytes(newest.stored_bytes)}
              </Row>
            ) : null}
            <Row label="Change log (WAL)">
              {!wal || !wal.enabled ? (
                <span className="font-medium text-destructive">Not archiving</span>
              ) : wal.failed_count > 0 && wal.last_failed_at && (!wal.last_archived_at || wal.last_failed_at > wal.last_archived_at) ? (
                <span className="font-medium text-destructive">
                  Failing since {formatWhen(wal.last_failed_at)}
                </span>
              ) : (
                <>
                  Shipped continuously
                  {wal.last_archived_at ? ` · last ${formatWhen(wal.last_archived_at)}` : ''}
                </>
              )}
            </Row>
            <Row label="Restore to any point">
              {s.restore_from ? (
                daysSince(s.restore_from) < 1 ? (
                  <>Since {formatWhen(s.restore_from)}</>
                ) : (
                  <>Within the last {daysSince(s.restore_from)} days</>
                )
              ) : (
                <span className="text-muted-foreground">After the first backup</span>
              )}
            </Row>
            <Row label="Stored in">{s.repository}</Row>
            <Row label="Projects’ files">
              <Files files={s.files} />
            </Row>
            <Row label="Last restore drill">
              {drill ? (
                <>
                  <span className={`font-medium ${drill.ok ? 'text-success' : 'text-destructive'}`}>
                    {drill.ok ? 'Passed' : 'Failed'} {formatWhen(drill.at)}
                  </span>{' '}
                  ·{' '}
                  {drill.duration_secs < 90
                    ? `${drill.duration_secs} s`
                    : `${Math.round(drill.duration_secs / 60)} min`}
                  {drill.target !== 'latest' ? ` · to ${drill.target}` : ''}
                </>
              ) : (
                <span className="text-warning">Never; run <span className="font-mono">sudo floor-backups drill</span> on the server</span>
              )}
            </Row>
            <Row label="Next backup">
              {s.running ? (
                <span className="font-medium text-accent-foreground">
                  {s.running.kind} backup running since {formatWhen(s.running.started_at)}
                </span>
              ) : s.next_run_at ? (
                formatDateTime(s.next_run_at)
              ) : (
                '—'
              )}
            </Row>
          </dl>
          {s.last_run && s.last_run.ok === false ? (
            <p className="m-0 text-[14px] text-destructive">Last backup failed: {s.last_run.message}</p>
          ) : null}
          {start.error ? (
            <p className="m-0 text-[14px] text-destructive" role="alert">
              {errorMessage(start.error)}
            </p>
          ) : null}
          <div className="flex flex-wrap gap-2">
            <Button
              variant="secondary"
              size="sm"
              disabled={!!s.running || start.isPending}
              onClick={() => start.mutate(undefined)}
            >
              {s.running ? 'Backing up…' : 'Back up now'}
            </Button>
            <Button variant="secondary" size="sm" onClick={() => setRestoring(true)}>
              Restore to a new server…
            </Button>
          </div>
        </>
      )}
      <RestoreDialog open={restoring} onOpenChange={setRestoring} />
    </Card>
  )
}
