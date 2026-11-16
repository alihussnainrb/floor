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
  tags,
  latest,
  onYank,
  busy,
  download,
}: {
  v: PackageVersion
  tags: string[]
  latest: boolean
  onYank: (yanked: boolean) => void
  busy: boolean
  /** Binaries: where the version's files download from. */
  download?: string
}) {
  const isLatest = latest || tags.includes('latest')
  const dot = v.yanked ? 'bg-warning' : isLatest ? 'bg-success' : tags.length ? 'bg-violet-500' : 'bg-border'
  return (
    <li className="flex gap-3.5 border-t border-divider px-5 py-3.5">
      <span aria-hidden="true" className={`mt-1.5 size-2.5 shrink-0 rounded-full ${dot}`} />
      <div className="flex min-w-0 flex-1 flex-wrap items-center gap-x-3.5 gap-y-1.5">
        <span className="font-mono text-sm break-all text-ink">{v.version}</span>
        {tags.map((t) => (
          <Badge key={t} tone={t === 'latest' ? 'success' : 'info'}>
            {t}
          </Badge>
        ))}
        {latest && !tags.includes('latest') ? <Badge tone="success">latest</Badge> : null}
        {v.yanked ? <Badge tone="warning">Yanked</Badge> : null}
        <span className="min-w-0 flex-[1_1_220px] text-[13px] text-subtle">
          {formatWhen(v.published_at)} · {v.published_by} · {formatBytes(v.size)}
        </span>
        <Button variant="secondary" size="sm" disabled={busy} onClick={() => onYank(!v.yanked)}>
          {v.yanked ? 'Unyank' : 'Yank'}
        </Button>
        {download && v.files?.length ? (
          <ul className="m-0 flex basis-full list-none flex-wrap gap-x-4 gap-y-1 p-0 text-[13px]">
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

/** One package (design: "Packages, set-up first"): how to install it, then every version. */
export function PackageDetailPage() {
  const params = useParams()
  const registry: PackageRegistry = params.registry === 'npm' || params.registry === 'binaries' ? params.registry : 'cargo'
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
  const tagsOf = (version: string) =>
    Object.entries(d?.tags ?? {})
      .filter(([, v]) => v === version)
      .map(([t]) => t)
  return (
    <>
      <Link to={paths.packages} className="inline-flex items-center gap-1.5 self-start text-[13px] font-bold no-underline">
        <ArrowLeftIcon className="size-3.5" aria-hidden="true" />
        Packages
      </Link>
      {q.error ? <Alert tone="danger">{errorMessage(q.error)}</Alert> : null}
      {yank.error ? <Alert tone="danger">{errorMessage(yank.error)}</Alert> : null}
      {q.isPending ? <p className="m-0 text-muted-foreground">Loading…</p> : null}
      {d ? (
        <>
          <Card className="flex flex-col gap-3.5 p-5">
            <div className="flex flex-wrap items-start justify-between gap-3">
              <div className="flex min-w-0 flex-col gap-1.5">
                <span className="text-xs font-extrabold tracking-wide text-accent-foreground uppercase">
                  {registry === 'cargo' ? 'Rust crate' : registry === 'npm' ? 'npm package' : 'Program'}
                </span>
                <h1 className="m-0 font-mono text-[26px] font-medium break-all text-ink">{d.package.name}</h1>
                {d.package.description ? <span className="text-[13px] text-subtle">{d.package.description}</span> : null}
              </div>
              <div className="flex flex-wrap gap-2">
                {Object.keys(d.tags).length > 0 ? (
                  Object.entries(d.tags).map(([t, v]) => (
                    <Badge key={t} tone={t === 'latest' ? 'success' : 'info'}>
                      {t} · {v}
                    </Badge>
                  ))
                ) : d.package.latest ? (
                  <Badge tone="success">latest · {d.package.latest}</Badge>
                ) : null}
              </div>
            </div>
            <CopyBlock text={d.install} label={`install ${d.package.name}`} />
            <span className="text-[13px] text-subtle">
              {registry === 'cargo' ? (
                <>
                  Sign in once with <code className="font-mono">cargo login --registry floor</code> and an access token; CI uses its deploy
                  token.
                </>
              ) : registry === 'npm' ? (
                <>
                  With <code className="font-mono">FLOOR_TOKEN</code> set to your access token, or CI's deploy token.
                </>
              ) : (
                <>Anyone can download it, no sign-in needed. Run the same command again to upgrade.</>
              )}
            </span>
          </Card>
          <Card>
            <CardHeader className="items-center justify-between">
              <CardTitle>Versions</CardTitle>
              <span className="text-[13px] text-subtle">{d.versions.length}, newest first</span>
            </CardHeader>
            <ul className="m-0 list-none p-0">
              {d.versions.map((v) => (
                <VersionRow
                  key={v.version}
                  v={v}
                  tags={tagsOf(v.version)}
                  latest={registry !== 'npm' && d.package.latest === v.version}
                  busy={yank.isPending}
                  download={registry === 'binaries' ? `${base}/packages/binaries/${encodeURIComponent(name)}` : undefined}
                  onYank={(yanked) => yank.mutate({ version: v.version, yanked })}
                />
              ))}
            </ul>
            <p className="m-0 border-t border-divider px-5 py-3 text-[13px] text-subtle">
              A yanked version still installs for lockfiles that have it, but nothing new picks it.
            </p>
          </Card>
          <Card className="flex-row flex-wrap items-center justify-between gap-4 border-destructive-border px-5 py-[18px]">
            <div className="min-w-0 flex-[1_1_300px]">
              <h2 className="m-0 text-base font-bold">Delete this package</h2>
              <p className="m-0 mt-0.5 text-subtle">
                Every version and file goes. Anything that still names it stops building; yank a version instead to keep those
                working.
              </p>
            </div>
            <Button
              variant="danger-outline"
              disabled={remove.isPending}
              onClick={() =>
                void confirm({
                  title: `Delete ${d.package.name}?`,
                  description: `Its ${d.versions.length === 1 ? 'version' : `${d.versions.length} versions`} and files are removed for good, and lockfiles that name it stop building.`,
                  confirmLabel: 'Delete package',
                  destructive: true,
                  typeToConfirm: d.package.name,
                  onConfirm: async () => {
                    await remove.mutateAsync()
                    navigate(paths.packages, { replace: true })
                  },
                })
              }
            >
              Delete package
            </Button>
          </Card>
        </>
      ) : null}
    </>
  )
}
