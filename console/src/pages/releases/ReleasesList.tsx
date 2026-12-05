import { UploadIcon } from 'lucide-react'
import { useState } from 'react'
import { Link } from 'react-router'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { PageHeader } from '@/components/layout/PageHeader'
import { AddSigningKeyDialog, UploadReleaseDialog } from '@/components/releases/ReleaseDialogs'
import { kindLabel, releaseName, RolloutSummary, SignatureCell } from '@/components/releases/shared'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Select } from '@/components/ui/select'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { errorMessage, type Release, type SigningKey } from '@/lib/api'
import { paths } from '@/lib/paths'
import { useProjects, useReleases, useRevokeSigningKey, useSigningKeys } from '@/lib/queries'
import { useProjectSlug } from '@/lib/scope'
import { cn, formatBytes, formatDate, formatWhen } from '@/lib/utils'

type TabId = 'all' | 'firmware' | 'model' | 'keys'

function TabButton({
  id,
  current,
  onSelect,
  children,
}: {
  id: TabId
  current: TabId
  onSelect: (id: TabId) => void
  children: React.ReactNode
}) {
  const active = id === current
  return (
    <button
      type="button"
      aria-pressed={active}
      onClick={() => onSelect(id)}
      className={cn(
        '-mb-px cursor-pointer border-0 border-b-2 bg-transparent px-0 py-2.5 font-[inherit]',
        active ? 'border-brand font-medium text-accent-foreground' : 'border-transparent font-medium text-subtle hover:text-heading',
      )}
    >
      {children}
    </button>
  )
}

function ReleasesTable({ rows }: { rows: Release[] }) {
  return (
    <Table stackBelow={1000} className="text-[14px]">
      <TableHeader>
        <tr>
          <TableHead>Release</TableHead>
          <TableHead>Kind</TableHead>
          <TableHead>Channel</TableHead>
          <TableHead>Signature</TableHead>
          <TableHead>Rollout</TableHead>
          <TableHead>Uploaded</TableHead>
        </tr>
      </TableHeader>
      <TableBody>
        {rows.map((r) => (
          <TableRow key={r.id} className="hover:bg-[#FBFCFC]">
            <TableCell className="py-3">
              <Link to={paths.release(r.project, r.id)} className="font-medium no-underline">
                {releaseName(r)}
              </Link>
              <div className="text-muted-foreground">
                {formatBytes(r.size_bytes)}
                {r.notes ? ` · ${r.notes}` : ''}
              </div>
            </TableCell>
            <TableCell>{kindLabel[r.kind]}</TableCell>
            <TableCell>{r.channel}</TableCell>
            <TableCell>
              <SignatureCell release={r} />
              {r.status === 'rejected' && r.problem ? <div className="text-muted-foreground">{r.problem}</div> : null}
            </TableCell>
            <TableCell>
              <RolloutSummary release={r} />
            </TableCell>
            <TableCell className="text-subtle">
              {formatWhen(r.created_at)} · {r.uploaded_by}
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

  const keys = results.flatMap((r) => r.data ?? []).filter((k) => !project || k.project === project)
  const error = results.find((r) => r.error)?.error
  const loading = (!scoped && projects.isPending) || results.some((r) => r.isPending)

  return (
    <>
      <div className="flex flex-wrap items-center justify-between gap-2.5">
        {scoped ? (
          <p className="m-0 text-[14px] text-subtle">Releases must be signed with one of these keys.</p>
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
        <Button variant="secondary" disabled={!project} onClick={() => setAdding(true)}>
          {project ? 'Add signing key' : 'Choose a project to add a key'}
        </Button>
      </div>
      <Card aria-label="Signing keys" className="overflow-hidden">
        {error ? (
          <p className="m-0 p-5 text-destructive">{errorMessage(error)}</p>
        ) : loading ? (
          <p className="m-0 p-5 text-muted-foreground">Loading keys…</p>
        ) : keys.length === 0 ? (
          <p className="m-0 p-5 text-[14px] text-subtle">
            No signing keys yet. Releases can't be verified until this project has one.
          </p>
        ) : (
          <Table stackBelow={760} className="text-[14px]">
            <TableHeader>
              <tr>
                <TableHead>Key</TableHead>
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
                    {k.revoked_at ? <Badge tone="neutral">Revoked {formatDate(k.revoked_at)}</Badge> : null}
                  </TableCell>
                  <TableCell className="font-mono break-all" title={k.fingerprint}>
                    {k.fingerprint.slice(0, 16)}…{k.fingerprint.slice(-8)}
                  </TableCell>
                  <TableCell className="text-subtle">{formatDate(k.created_at)}</TableCell>
                  <TableCell>
                    {k.revoked_at ? null : (
                      <div className="flex justify-end">
                        <Button size="sm" variant="danger-outline" onClick={() => setRevoking(k)}>
                          Revoke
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
        title={`Revoke ${revoking?.name ?? ''}?`}
        description="Floor stops accepting new releases signed with this key. Releases it already verified keep rolling out."
        confirmLabel="Revoke key"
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
  const [tab, setTab] = useState<TabId>('all')
  const [uploading, setUploading] = useState(false)
  const all = (releases.data ?? []).filter((r) => !scoped || r.project === scoped)
  const firmware = all.filter((r) => r.kind === 'firmware')
  const models = all.filter((r) => r.kind === 'model')
  const rows = tab === 'firmware' ? firmware : tab === 'model' ? models : all

  return (
    <>
      <PageHeader
        title="Releases"
        description="This project's signed firmware and edge AI models. CI builds and signs them; Floor checks the signature, stores them and rolls them out in rings."
        actions={
          <Button onClick={() => setUploading(true)}>
            <UploadIcon className="size-[18px]" aria-hidden="true" />
            Upload release
          </Button>
        }
      />

      <div role="group" aria-label="Release kinds" className="-mt-1 flex flex-wrap gap-6 border-b border-border">
        <TabButton id="all" current={tab} onSelect={setTab}>
          All <span className="font-medium text-subtle">{all.length}</span>
        </TabButton>
        <TabButton id="firmware" current={tab} onSelect={setTab}>
          Firmware <span className="font-medium text-subtle">{firmware.length}</span>
        </TabButton>
        <TabButton id="model" current={tab} onSelect={setTab}>
          Edge models <span className="font-medium text-subtle">{models.length}</span>
        </TabButton>
        <TabButton id="keys" current={tab} onSelect={setTab}>
          Signing keys
        </TabButton>
      </div>

      {tab === 'keys' ? (
        <SigningKeys />
      ) : (
        <Card aria-label="Releases" className="overflow-hidden">
          {releases.error ? (
            <p className="m-0 p-5 text-destructive">{errorMessage(releases.error)}</p>
          ) : releases.isPending ? (
            <p className="m-0 p-5 text-muted-foreground">Loading releases…</p>
          ) : rows.length === 0 ? (
            <p className="m-0 p-5 text-[14px] text-subtle">
              No releases {tab === 'all' ? 'yet' : 'of this kind'}. Add a signing key, then upload from CI.
            </p>
          ) : (
            <ReleasesTable rows={rows} />
          )}
        </Card>
      )}

      <Card aria-labelledby="rl-cli" className="flex-row flex-wrap items-center gap-4 px-5 py-4.5">
        <div className="flex-[1_1_300px]">
          <h2 id="rl-cli" className="m-0 text-base font-medium text-heading">
            Uploading from CI
          </h2>
          <p className="m-0 mt-0.5 text-subtle">
            Sign with the key in your CI secrets, then upload. Floor refuses files whose signature doesn't match a
            registered public key.
          </p>
        </div>
        <code className="min-w-0 flex-[1_1_460px] rounded-lg bg-navy px-3.5 py-3 font-mono text-[13px] leading-[1.7] break-all text-[#E4E8E4]">
          floor releases upload {scoped ?? '<project>'} sl-gateway 3.0.12 build/gw.bin --sig build/gw.bin.sig --channel beta
        </code>
      </Card>

      <UploadReleaseDialog open={uploading} onOpenChange={setUploading} />
    </>
  )
}
