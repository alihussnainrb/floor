import { ArrowLeftIcon } from 'lucide-react'
import { Link, useNavigate, useParams } from 'react-router'

import { useConfirm } from '@/components/Confirm'
import { CopyBlock } from '@/components/CopyBlock'
import { useDocumentTitle } from '@/lib/media'
import { Alert } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardHeader, CardTitle } from '@/components/ui/card'
import { errorMessage, type PackageRegistry, type PackageVersion } from '@/lib/api'
import { paths } from '@/lib/paths'
import { useDeletePackage, usePackage, useSetYanked, useSettings } from '@/lib/queries'
import { formatBytes, formatWhen } from '@/lib/utils'

function VersionRow({
  v,
  latest,
  onYank,
  busy,
  download,
}: {
  v: PackageVersion
  latest: boolean
  onYank: (yanked: boolean) => void
  busy: boolean
  /** Binaries: where the version's files download from. */
  download?: string
}) {
  const dot = v.yanked ? 'bg-warning' : latest ? 'bg-success' : 'bg-border'
  return (
    <li className="flex gap-3.5 border-t border-divider px-5 py-3.5">
      <span aria-hidden="true" className={`mt-1.5 size-2.5 shrink-0 rounded-full ${dot}`} />
      <div className="flex min-w-0 flex-1 flex-wrap items-center gap-x-3.5 gap-y-1.5">
        <span className="font-mono text-sm break-all text-ink">{v.version}</span>
        {latest ? <Badge tone="success">latest</Badge> : null}
        {v.yanked ? <Badge tone="warning">Yanked</Badge> : null}
        <span className="min-w-0 flex-[1_1_220px] text-[14px] text-subtle">
          {formatWhen(v.published_at)} · {v.published_by} · {formatBytes(v.size)}
        </span>
        <Button variant="secondary" size="sm" disabled={busy} onClick={() => onYank(!v.yanked)}>
          {v.yanked ? 'Unyank' : 'Yank'}
        </Button>
        {download && v.files?.length ? (
          <ul className="m-0 flex basis-full list-none flex-wrap gap-x-4 gap-y-1 p-0 text-[14px]">
            {v.files.map((f) => (
              <li key={f.name} className="min-w-0 break-all">
                <a href={`${download}/${encodeURIComponent(v.version)}/${encodeURIComponent(f.name)}`} className="font-mono">
                  {f.name}
                </a>{' '}
                <span className="text-subtle">{formatBytes(f.size)}</span>
              </li>
            ))}
            <li>
              <a href={`${download}/${encodeURIComponent(v.version)}/SHA256SUMS`} className="font-mono">
                SHA256SUMS
              </a>
            </li>
          </ul>
        ) : null}
      </div>
    </li>
  )
}

/** One program (the floor CLI): how to install it, then every version. */
export function PackageDetailPage() {
  const params = useParams()
  const registry: PackageRegistry = 'binaries'
  const settings = useSettings()
  const base = (settings.data?.public_url ?? window.location.origin).replace(/\/$/, '')
  const name = params.name ?? ''
  const q = usePackage(registry, name)
  const yank = useSetYanked(registry, name)
  const remove = useDeletePackage(registry, name)
  const confirm = useConfirm()
  const navigate = useNavigate()
  useDocumentTitle(name)
  const d = q.data
  return (
    <>
      <Link to={paths.packages} className="inline-flex items-center gap-1.5 self-start text-[14px] font-medium no-underline">
        <ArrowLeftIcon className="size-3.5" aria-hidden="true" />
        CLI releases
      </Link>
      {q.error ? <Alert tone="danger">{errorMessage(q.error)}</Alert> : null}
      {yank.error ? <Alert tone="danger">{errorMessage(yank.error)}</Alert> : null}
      {q.isPending ? <p className="m-0 text-muted-foreground">Loading…</p> : null}
      {d ? (
        <>
          <Card className="flex flex-col gap-3.5 p-5">
            <div className="flex flex-wrap items-start justify-between gap-3">
              <div className="flex min-w-0 flex-col gap-1.5">
                <span className="text-[13px] font-medium tracking-wide text-accent-foreground uppercase">
                  Program
                </span>
                <h1 className="m-0 font-mono text-[26px] font-medium break-all text-ink">{d.package.name}</h1>
                {d.package.description ? <span className="text-[14px] text-subtle">{d.package.description}</span> : null}
              </div>
              <div className="flex flex-wrap gap-2">
                {d.package.latest ? <Badge tone="success">latest · {d.package.latest}</Badge> : null}
              </div>
            </div>
            <CopyBlock text={d.install} label={`install ${d.package.name}`} />
            <span className="text-[14px] text-subtle">
              Anyone can download it, no sign-in needed. Run the same command again to upgrade.
            </span>
          </Card>
          <Card>
            <CardHeader className="items-center justify-between">
              <CardTitle>Versions</CardTitle>
              <span className="text-[14px] text-subtle">{d.versions.length}, newest first</span>
            </CardHeader>
            <ul className="m-0 list-none p-0">
              {d.versions.map((v) => (
                <VersionRow
                  key={v.version}
                  v={v}
                  latest={d.package.latest === v.version}
                  busy={yank.isPending}
                  download={`${base}/packages/binaries/${encodeURIComponent(name)}`}
                  onYank={(yanked) => yank.mutate({ version: v.version, yanked })}
                />
              ))}
            </ul>
            <p className="m-0 border-t border-divider px-5 py-3 text-[14px] text-subtle">
              A yanked version still downloads by name, but the installers no longer pick it.
            </p>
          </Card>
          <Card className="flex-row flex-wrap items-center justify-between gap-4 border-destructive-border px-5 py-[18px]">
            <div className="min-w-0 flex-[1_1_300px]">
              <h2 className="m-0 text-base font-medium">Delete this program</h2>
              <p className="m-0 mt-0.5 text-subtle">
                Every version and file goes, and the installers stop working for it. Yank a version instead to keep the others.
              </p>
            </div>
            <Button
              variant="danger-outline"
              disabled={remove.isPending}
              onClick={() =>
                void confirm({
                  title: `Delete ${d.package.name}?`,
                  description: `Its ${d.versions.length === 1 ? 'version' : `${d.versions.length} versions`} and files are removed for good.`,
                  confirmLabel: 'Delete program',
                  destructive: true,
                  typeToConfirm: d.package.name,
                  onConfirm: async () => {
                    await remove.mutateAsync()
                    navigate(paths.packages, { replace: true })
                  },
                })
              }
            >
              Delete program
            </Button>
          </Card>
        </>
      ) : null}
    </>
  )
}
