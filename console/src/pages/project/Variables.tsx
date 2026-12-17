import { Card } from '@/components/ui/card'
import { PageHeader } from '@/components/layout/PageHeader'
import { DeployVariablesCard } from '@/components/project/DeployVariablesCard'
import { SecretsCard } from '@/components/project/SecretsCard'
import { useProjectSlug } from '@/lib/scope'

const SET_BY_FLOOR: [string, (slug: string) => string][] = [
  ['PORT', () => 'The port your app listens on'],
  ['DATABASE_URL', (s) => `The ${s} database, unless you set your own`],
  ['FLOOR_CACHE_URL', () => "The project's cache. REDIS_URL too, unless you set your own"],
  ['FLOOR_PROJECT', (s) => s],
  ['FLOOR_ENVIRONMENT', () => 'production, or the environment’s name'],
  ['FLOOR_DEPLOYMENT', () => 'The id of the deploy that is running'],
]

/** Settings › Variables and secrets. */
export function Variables() {
  const slug = useProjectSlug() ?? ''
  return (
    <div className="flex flex-col gap-6">
      <PageHeader
        title="Variables and secrets"
        description="For deploys: environment variables, applied on the next deploy. For apps: values read while they run. Secure values can't be read back."
      />
      <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
        <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-5">
          <DeployVariablesCard slug={slug} />
          <SecretsCard slug={slug} />
          <Card className="gap-0 overflow-hidden p-0" aria-labelledby="vr-floor">
            <div className="flex flex-col gap-0.5 border-b border-divider px-5 py-3.5">
              <h2 id="vr-floor" className="m-0 text-[15px] font-medium text-heading">
                Set by Floor
              </h2>
              <span className="text-[13px] text-muted-foreground">Every deploy gets these. Names starting FLOOR_ and PORT are Floor&apos;s.</span>
            </div>
            <table className="w-full border-collapse text-[14px]">
              <thead>
                <tr className="border-b border-divider text-left text-[12.5px] text-muted-foreground">
                  <th className="w-[38%] px-5 py-2.5 font-normal">Name</th>
                  <th className="px-3 py-2.5 font-normal">What it is</th>
                </tr>
              </thead>
              <tbody>
                {SET_BY_FLOOR.map(([n, what]) => (
                  <tr key={n} className="border-divider [&:not(:last-child)]:border-b">
                    <td className="px-5 py-2.5 font-mono text-[13px] text-ink">{n}</td>
                    <td className="px-3 py-2.5 text-muted-foreground">{what(slug)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </Card>
        </div>
        <aside className="flex min-w-0 flex-[1_1_260px] flex-col gap-7 text-[14px] lg:max-w-[320px] lg:border-l lg:border-divider lg:pl-8">
          <section className="flex flex-col gap-3">
            <h3 className="m-0 text-[12px] font-medium text-faint">Reading a value for apps</h3>
            <pre className="m-0 overflow-auto rounded-lg border border-divider bg-[color-mix(in_oklab,var(--ink)_3%,var(--card))] px-3.5 py-3 font-mono text-[12px] leading-relaxed text-ink">
              {`let key = cx
    .secret("MAPS_KEY")
    .await?;`}
            </pre>
            <span className="text-[13px] text-faint">Plain values and secrets read the same way. A change reaches running apps without a deploy.</span>
          </section>
          <section className="flex flex-col gap-2">
            <h3 className="m-0 text-[12px] font-medium text-faint">Secure values</h3>
            <span className="text-[13.5px] text-muted-foreground">
              Turn on Secure for keys and passwords. They&apos;re encrypted, and can only be replaced, never shown again.
            </span>
          </section>
          <section className="flex flex-col gap-3">
            <h3 className="m-0 text-[12px] font-medium text-faint">From the CLI</h3>
            <pre className="m-0 overflow-auto rounded-lg border border-divider bg-[color-mix(in_oklab,var(--ink)_3%,var(--card))] px-3.5 py-3 font-mono text-[12px] leading-relaxed text-ink">
              {`floor secrets set ${slug || 'sl'} \\
  REPORT_TIMEZONE \\
  --value Asia/Karachi \\
  --plain`}
            </pre>
          </section>
        </aside>
      </div>
    </div>
  )
}
