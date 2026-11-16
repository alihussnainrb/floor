import { useState } from 'react'
import { Link } from 'react-router'

import { CopyBlock } from '@/components/CopyBlock'
import { PageHeader } from '@/components/layout/PageHeader'
import { Alert } from '@/components/ui/alert'
import { Card, CardHeader, CardTitle } from '@/components/ui/card'
import { errorMessage, type Package } from '@/lib/api'
import { paths } from '@/lib/paths'
import { usePackages, useSettings } from '@/lib/queries'
import { cn, formatWhen } from '@/lib/utils'

type Lang = 'rust' | 'js'

/** The three steps that connect a repo, with this Floor's address in them. */
function steps(lang: Lang, base: string) {
  const host = base.replace(/^https?:\/\//, '')
  if (lang === 'rust') {
    return [
      {
        title: 'Point Cargo at Floor',
        code: `[registries.floor]\nindex = "sparse+${base}/packages/cargo/"\ncredential-provider = "cargo:token"`,
        note: (
          <>
            In <code className="font-mono">.cargo/config.toml</code>, once per repo.
          </>
        ),
      },
      {
        title: 'Sign in once',
        code: 'cargo login --registry floor',
        note: (
          <>
            Paste an access token from <Link to={paths.tokens}>Tokens and AI tools</Link>. CI sets{' '}
            <code className="font-mono">CARGO_REGISTRIES_FLOOR_TOKEN</code> to its deploy token.
          </>
        ),
      },
      {
        title: 'Depend, or publish',
        code: 'floor-sdk = { version = "0.4", registry = "floor" }\n\ncargo publish --registry floor',
        note: (
          <>
            A crate we publish says <code className="font-mono">publish = ["floor"]</code>, so it never goes to crates.io.
          </>
        ),
      },
    ]
  }
  return [
    {
      title: 'Point npm and Bun at Floor',
      code: `@inlights:registry=${base}/packages/npm/\n//${host}/packages/npm/:_authToken=\${FLOOR_TOKEN}`,
      note: (
        <>
          In <code className="font-mono">.npmrc</code>, once per repo. Everything outside <code className="font-mono">@inlights</code>{' '}
          still comes from npmjs.
        </>
      ),
    },
    {
      title: 'Set your token',
      code: 'export FLOOR_TOKEN=flp_…',
      note: (
        <>
          An access token from <Link to={paths.tokens}>Tokens and AI tools</Link>. In CI, the run's deploy token.
        </>
      ),
    },
    { title: 'Install, or publish', code: 'bun add @inlights/floor\n\nbun publish', note: <>npm works the same way.</> },
  ]
}

function SetUp() {
  const settings = useSettings()
  const [lang, setLang] = useState<Lang>('rust')
  const base = (settings.data?.public_url ?? window.location.origin).replace(/\/$/, '')
  return (
    <Card>
      <CardHeader className="flex-wrap items-center justify-between gap-3">
        <CardTitle>Set up a repo</CardTitle>
        <div role="group" aria-label="Language" className="inline-flex flex-wrap gap-1 rounded-lg bg-muted p-[3px]">
          {(
            [
              ['rust', 'Rust'],
              ['js', 'JavaScript'],
            ] as const
          ).map(([id, label]) => (
            <button
              key={id}
              type="button"
              aria-pressed={lang === id}
              onClick={() => setLang(id)}
              className={cn(
                'min-h-[34px] cursor-pointer rounded-md px-3.5 font-semibold',
                lang === id ? 'bg-white font-bold text-heading shadow-sm' : 'text-subtle hover:text-heading',
              )}
            >
              {label}
            </button>
          ))}
        </div>
      </CardHeader>
      <ol className="m-0 grid list-none gap-4 px-5 pb-5 [grid-template-columns:repeat(auto-fit,minmax(min(100%,260px),1fr))]">
        {steps(lang, base).map((s, i) => (
          <li key={s.title} className="flex min-w-0 gap-3">
            <span
              aria-hidden="true"
              className="flex size-[26px] shrink-0 items-center justify-center rounded-full bg-accent text-[13px] font-extrabold text-accent-foreground"
            >
              {i + 1}
            </span>
            <div className="flex min-w-0 flex-1 flex-col gap-1.5">
              <span className="font-bold text-heading">{s.title}</span>
              <CopyBlock text={s.code} label={s.title} />
              <span className="text-[13px] text-subtle">{s.note}</span>
            </div>
          </li>
        ))}
      </ol>
    </Card>
  )
}

function Column({ title, aside, items, empty }: { title: string; aside: string; items: Package[]; empty: React.ReactNode }) {
  return (
    <Card className="min-w-0 flex-[1_1_340px]">
      <CardHeader className="items-center justify-between">
        <CardTitle>{title}</CardTitle>
        <span className="text-[13px] text-subtle">{aside}</span>
      </CardHeader>
      {items.length === 0 ? (
        <p className="m-0 border-t border-divider px-5 py-4 text-[13px] text-subtle">{empty}</p>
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
                <span className="basis-full text-[13px] text-subtle">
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

/**
 * Floor's own packages (design: "Packages, set-up first"): how to connect a repo on top, then
 * our crates, npm packages and programs side by side.
 */
export function Packages() {
  const packages = usePackages()
  const all = packages.data ?? []
  const crates = all.filter((p) => p.registry === 'cargo')
  const npm = all.filter((p) => p.registry === 'npm')
  const programs = all.filter((p) => p.registry === 'binaries')
  return (
    <>
      <PageHeader
        title="Packages"
        description="Our crates and npm packages, kept here instead of crates.io and npmjs, and our programs. Crates and packages install with a Floor token; programs download for anyone."
      />
      <SetUp />
      {packages.error ? <Alert tone="danger">{errorMessage(packages.error)}</Alert> : null}
      {packages.isPending ? (
        <p className="m-0 text-muted-foreground">Loading packages…</p>
      ) : (
        <div className="flex flex-wrap items-start gap-5">
          <Column
            title="Rust crates"
            aside={String(crates.length)}
            items={crates}
            empty={
              <>
                No crates yet. Publish one with <code className="font-mono">cargo publish --registry floor</code>.
              </>
            }
          />
          <Column
            title="npm packages"
            aside={`${npm.length} · @inlights`}
            items={npm}
            empty={
              <>
                No packages yet. Publish one with <code className="font-mono">bun publish</code>.
              </>
            }
          />
          <Column
            title="Programs"
            aside={String(programs.length)}
            items={programs}
            empty={<>No programs yet. The floor CLI's release workflow publishes it here.</>}
          />
        </div>
      )}
    </>
  )
}
