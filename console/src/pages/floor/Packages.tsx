import { Link } from 'react-router'

import { CopyBlock } from '@/components/CopyBlock'
import { PageHeader } from '@/components/layout/PageHeader'
import { Alert } from '@/components/ui/alert'
import { Card, CardHeader, CardTitle } from '@/components/ui/card'
import { errorMessage, type Package } from '@/lib/api'
import { paths } from '@/lib/paths'
import { usePackages, useSettings } from '@/lib/queries'
import { formatWhen } from '@/lib/utils'

/** How a machine gets the floor CLI, with this Floor's address in it. */
function Install() {
  const settings = useSettings()
  const base = (settings.data?.public_url ?? window.location.origin).replace(/\/$/, '')
  return (
    <Card className="flex flex-col gap-3.5 p-5">
      <CardTitle>Install the floor CLI</CardTitle>
      <div className="grid gap-4 [grid-template-columns:repeat(auto-fit,minmax(min(100%,260px),1fr))]">
        <div className="flex min-w-0 flex-col gap-1.5">
          <span className="font-medium text-heading">Linux and macOS</span>
          <CopyBlock text={`curl -fsSL ${base}/install.sh | sh`} label="Linux and macOS" />
        </div>
        <div className="flex min-w-0 flex-col gap-1.5">
          <span className="font-medium text-heading">Windows (PowerShell)</span>
          <CopyBlock text={`irm ${base}/install.ps1 | iex`} label="Windows" />
        </div>
      </div>
      <span className="text-[14px] text-subtle">
        Anyone can download it, no sign-in needed. Floor&rsquo;s crates and npm packages are on crates.io and npmjs.
      </span>
    </Card>
  )
}

function Column({ title, aside, items, empty }: { title: string; aside: string; items: Package[]; empty: React.ReactNode }) {
  return (
    <Card className="min-w-0 flex-[1_1_340px]">
      <CardHeader className="items-center justify-between">
        <CardTitle>{title}</CardTitle>
        <span className="text-[14px] text-subtle">{aside}</span>
      </CardHeader>
      {items.length === 0 ? (
        <p className="m-0 border-t border-divider px-5 py-4 text-[14px] text-subtle">{empty}</p>
      ) : (
        <ul className="m-0 list-none p-0">
          {items.map((p) => (
            <li key={p.name} className="border-t border-divider">
              <Link
                to={paths.package(p.registry, p.name)}
                className="flex flex-wrap items-center gap-x-3 gap-y-1 px-5 py-3.5 text-foreground no-underline hover:bg-muted/50"
              >
                <span className="min-w-0 flex-[1_1_140px] font-mono text-sm break-all text-ink">{p.name}</span>
                {p.latest ? (
                  <span className="rounded-md bg-muted px-2 py-0.5 font-mono text-[12.5px] text-ink">{p.latest}</span>
                ) : null}
                <span className="basis-full text-[14px] text-subtle">
                  {p.description ? `${p.description} · ` : ''}
                  {p.versions === 1 ? '1 version' : `${p.versions} versions`} · {formatWhen(p.updated_at)}
                </span>
              </Link>
            </li>
          ))}
        </ul>
      )}
    </Card>
  )
}

/** The floor CLI's releases, which floord serves with its installers. */
export function Packages() {
  const packages = usePackages()
  const programs = (packages.data ?? []).filter((p) => p.registry === 'binaries')
  return (
    <>
      <PageHeader title="CLI releases" description="The floor command-line tool, built for each platform and served from here." />
      <Install />
      {packages.error ? <Alert tone="danger">{errorMessage(packages.error)}</Alert> : null}
      {packages.isPending ? (
        <p className="m-0 text-muted-foreground">Loading releases…</p>
      ) : (
        <div className="flex flex-wrap items-start gap-5">
          <Column
            title="Programs"
            aside={String(programs.length)}
            items={programs}
            empty={<>No releases yet. The floor CLI&rsquo;s release workflow publishes them here.</>}
          />
        </div>
      )}
    </>
  )
}
