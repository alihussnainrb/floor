import { PackageIcon, PlusIcon, UploadIcon } from 'lucide-react'
import { useState } from 'react'
import { Link, useNavigate } from 'react-router'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { CopyBlock } from '@/components/CopyBlock'
import { EmptyState } from '@/components/layout/EmptyState'
import { LoadError } from '@/components/layout/LoadError'
import { PageHeader } from '@/components/layout/PageHeader'
import { AddSigningKeyDialog, UploadReleaseDialog } from '@/components/releases/ReleaseDialogs'
import { kindLabel, RolloutSummary, SignatureCell } from '@/components/releases/shared'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Select } from '@/components/ui/select'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { SkeletonRows } from '@/components/ui/skeleton'
import { type Release, type SigningKey } from '@/lib/api'
import { paths } from '@/lib/paths'
import { useProject, useProjects, useReleases, useRevokeSigningKey, useSigningKeys } from '@/lib/queries'
import { useProjectSlug } from '@/lib/scope'
import { formatAgo, formatBytes, formatDate, formatWhen } from '@/lib/utils'

type TabId = 'all' | 'firmware' | 'model'

/** The newer release of the same target and kind that took over, for "Done, replaced by 2.4.1". */
function replacedBy(r: Release, all: Release[]) {
  const newer = all.filter(
    (x) => x.target === r.target && x.kind === r.kind && x.created_at > r.created_at && x.rollout && x.rollout.state !== 'aborted',
  )
  return newer.length ? newer[newer.length - 1].version : undefined
}

function ReleasesTable({ rows, all }: { rows: Release[]; all: Release[] }) {
  const navigate = useNavigate()
  return (
    <Table stackBelow={1000} stack="lines" className="text-[14px]">
      <TableHeader>
        <tr>
          <TableHead>Release</TableHead>
          <TableHead>Kind</TableHead>
          <TableHead>Channel</TableHead>
          <TableHead>Signature</TableHead>
          <TableHead className="w-[280px]">Rollout</TableHead>
          <TableHead className="text-right">Uploaded</TableHead>
        </tr>
      </TableHeader>
      <TableBody>
        {rows.map((r) => (
          <TableRow key={r.id} className="cursor-pointer hover:bg-inner" onClick={() => navigate(paths.release(r.project, r.id))}>
            <TableCell className="py-3">
              <Link to={paths.release(r.project, r.id)} className="font-mono font-medium text-heading no-underline" onClick={(e) => e.stopPropagation()}>
                {r.target} {r.version}
              </Link>
              <div className="text-muted-foreground">{r.notes || formatBytes(r.size_bytes)}</div>
            </TableCell>
            <TableCell>{kindLabel[r.kind]}</TableCell>
            <TableCell>
              <Badge tone={r.channel === 'beta' ? 'info' : 'neutral'}>{r.channel}</Badge>
            </TableCell>
            <TableCell>
              <SignatureCell release={r} />
            </TableCell>
            <TableCell data-line className="stacked:pt-1.5!">
              <RolloutSummary release={r} replacedBy={replacedBy(r, all)} />
            </TableCell>
            <TableCell className="text-right whitespace-nowrap text-muted-foreground" title={`${formatWhen(r.created_at)} by ${r.uploaded_by}`}>
              {formatAgo(r.created_at)}
            </TableCell>
          </TableRow>
        ))}
      </TableBody>
    </Table>
  )
}

function SigningKeys() {
  const scoped = useProjectSlug()
  const projects = useProjects()
  const slugs = scoped ? [scoped] : (projects.data ?? []).map((p) => p.slug)
  const results = useSigningKeys(slugs)
  const revoke = useRevokeSigningKey()
  const [chosen, setProject] = useState('')
  const project = scoped ?? chosen
  const [adding, setAdding] = useState(false)
  const [revoking, setRevoking] = useState<SigningKey | null>(null)

  const keys = results
    .flatMap((r) => r.data ?? [])
    .filter((k) => !project || k.project === project)
    .sort((a, b) => Number(!!a.revoked_at) - Number(!!b.revoked_at) || b.created_at.localeCompare(a.created_at))
  const error = results.find((r) => r.isLoadingError)?.error
  const loading = (!scoped && projects.isPending) || results.some((r) => r.isPending)

  return (
    <>
      <Card aria-labelledby="rl-keys" className="gap-0 overflow-hidden p-0">
      <div className="flex flex-wrap items-center justify-between gap-2.5 border-b border-divider px-4 py-3.5">
        {scoped ? (
          <div>
            <h2 id="rl-keys" className="m-0 text-[15px] font-medium text-heading">
              Signing keys
            </h2>
            <p className="m-0 mt-0.5 text-[13.5px] text-muted-foreground">Releases must be signed with one of these keys.</p>
          </div>
        ) : (
          <Select
            aria-label="Project"
            value={project}
            onValueChange={setProject}
            className="min-w-40"
            options={[
              { value: '', label: 'All projects' },
              ...(projects.data ?? []).map((p) => ({ value: p.slug, label: p.name })),
            ]}
          />
        )}
        <Button variant="secondary" size="sm" disabled={!project} onClick={() => setAdding(true)}>
          <PlusIcon />
          {project ? 'Add a key' : 'Choose a project to add a key'}
        </Button>
      </div>
        {error ? (
          <LoadError error={error} what="the signing keys" />
        ) : loading ? (
          <SkeletonRows />
        ) : keys.length === 0 ? (
          <p className="m-0 px-4 py-4 text-[14px] text-subtle">
            No signing keys yet. Releases can't be verified until this project has one.
          </p>
        ) : (
          <Table stackBelow={760} stack="lines" className="text-[14px]">
            <TableHeader>
              <tr>
                <TableHead>Name</TableHead>
                <TableHead>Fingerprint (SHA-256)</TableHead>
                <TableHead>Added</TableHead>
                <TableHead>
                  <span className="sr-only">Actions</span>
                </TableHead>
              </tr>
            </TableHeader>
            <TableBody>
              {keys.map((k) => (
                <TableRow key={k.id}>
                  <TableCell className="font-mono font-medium text-heading">
                    {k.name}{' '}
                    {k.revoked_at ? <Badge tone="neutral" className="font-sans">Retired {formatDate(k.revoked_at)}</Badge> : null}
                  </TableCell>
                  <TableCell className="font-mono text-muted-foreground" title={k.fingerprint}>
                    {k.fingerprint.slice(0, 16).replace(/(.{4})/g, '$1 ')}…
                  </TableCell>
                  <TableCell className="text-subtle">{formatDate(k.created_at)}</TableCell>
                  <TableCell>
                    {k.revoked_at ? null : (
                      <div className="flex justify-end">
                        <Button size="sm" variant="ghost" onClick={() => setRevoking(k)}>
                          Retire
                        </Button>
                      </div>
                    )}
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        )}
      </Card>
      {project ? <AddSigningKeyDialog project={project} open={adding} onOpenChange={setAdding} /> : null}
      <ConfirmDialog
        open={!!revoking}
        onOpenChange={(o) => !o && setRevoking(null)}
        title={`Retire ${revoking?.name ?? ''}?`}
        description="Floor stops accepting new releases signed with this key. Releases it already verified keep rolling out."
        confirmLabel="Retire key"
        onConfirm={() =>
          revoking ? revoke.mutateAsync({ slug: revoking.project, name: revoking.name }) : Promise.resolve()
        }
      />
    </>
  )
}

export function ReleasesList() {
  const scoped = useProjectSlug()
  const releases = useReleases(true, scoped)
  const project = useProject(scoped ?? '').data
  const [tab, setTab] = useState<TabId>('all')
  const [uploading, setUploading] = useState(false)
  const all = (releases.data ?? []).filter((r) => !scoped || r.project === scoped)
  const firmware = all.filter((r) => r.kind === 'firmware')
  const models = all.filter((r) => r.kind === 'model')
  const rows = tab === 'firmware' ? firmware : tab === 'model' ? models : all
  const last = firmware[0]
  const command = `floor releases upload ${scoped ?? '<project>'} ${last?.target ?? '<device type>'} ${last ? nextVersion(last.version) : '1.0.0'} firmware.bin \\\n  --sig firmware.sig --channel stable`

  return (
    <>
      <PageHeader
        title="Releases"
        description={`Firmware and models for ${project?.name ?? 'this project'}. Floor checks each file's signature before any device gets it.`}
        actions={
          <Button variant="secondary" onClick={() => setUploading(true)}>
            <UploadIcon aria-hidden="true" />
            Upload release
          </Button>
        }
      />

      {releases.isSuccess && all.length === 0 ? (
        <EmptyState icon={PackageIcon} title="No releases yet">
          Add the key your CI signs with, upload a build, then roll it out ring by ring. A rollout pauses itself when devices start failing.
        </EmptyState>
      ) : (
        <Card aria-label="Releases" className="gap-0 overflow-hidden p-0">
          <div className="border-b border-divider px-4 py-3">
            <ToggleGroup type="single" variant="segment" size="sm" value={tab} onValueChange={(v) => v && setTab(v as TabId)} aria-label="Release kinds">
              <ToggleGroupItem value="all">All</ToggleGroupItem>
              <ToggleGroupItem value="firmware">Firmware</ToggleGroupItem>
              <ToggleGroupItem value="model">Models</ToggleGroupItem>
            </ToggleGroup>
          </div>
          {releases.isLoadingError ? (
            <LoadError error={releases.error} what="the releases" />
          ) : releases.isPending ? (
            <SkeletonRows rows={5} />
          ) : rows.length === 0 ? (
            <p className="m-0 px-4 py-4 text-[14px] text-subtle">
              No {tab === 'model' ? 'models' : 'firmware'} yet.
            </p>
          ) : (
            <ReleasesTable rows={rows} all={all} />
          )}
        </Card>
      )}

      <SigningKeys />

      <Card aria-labelledby="rl-cli" className="gap-0 p-0">
        <div className="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-0.5 border-b border-divider px-4 py-3.5">
          <h2 id="rl-cli" className="m-0 text-[15px] font-medium text-heading">
            Upload {last || !releases.isSuccess ? 'the next one' : 'the first one'}
          </h2>
          <span className="text-[13px] text-muted-foreground">From CI, with the key in your CI secrets</span>
        </div>
        <div className="p-4">
          <CopyBlock text={command} label="the upload command" />
        </div>
      </Card>

      <UploadReleaseDialog open={uploading} onOpenChange={setUploading} />
    </>
  )
}

/** 2.4.1 → 2.4.2; anything else is left as it is. */
function nextVersion(v: string) {
  const m = /^(\d+)\.(\d+)\.(\d+)$/.exec(v)
  return m ? `${m[1]}.${m[2]}.${Number(m[3]) + 1}` : v
}
