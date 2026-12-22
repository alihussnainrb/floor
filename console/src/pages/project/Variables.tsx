import { Card, CardHeader, CardTitle } from '@/components/ui/card'
import { PageHeader } from '@/components/layout/PageHeader'
import { RailSection } from '@/components/layout/Rail'
import { DeployVariablesCard } from '@/components/project/DeployVariablesCard'
import { SecretsCard } from '@/components/project/SecretsCard'
import { useProjectSlug } from '@/lib/scope'

const SET_BY_FLOOR: [string, (slug: string) => string][] = [
  ['PORT', () => 'The port your app listens on'],
  ['DATABASE_URL', (s) => `The ${s} database, unless you set your own`],
  ['FLOOR_CACHE_URL', () => "The project's cache. REDIS_URL too, unless you set your own"],
  ['FLOOR_PROJECT', (s) => s],
  ['FLOOR_ENVIRONMENT', () => 'production, or the environment’s name'],
  ['FLOOR_URL', () => 'This Floor’s address, for its API'],
  ['FLOOR_DEPLOYMENT', () => 'The id of the deploy that is running'],
]

const Code = ({ children }: { children: string }) => (
  <pre className="m-0 overflow-auto rounded-lg border border-divider bg-inner px-3.5 py-3 font-mono text-[12px] leading-relaxed text-ink">{children}</pre>
)

/** Settings › Variables and secrets. */
export function Variables() {
  const slug = useProjectSlug() ?? ''
  return (
    <div className="flex flex-col gap-6">
      <PageHeader
        title="Variables and secrets"
        description="Settings and keys your code reads. Each environment has its own."
      />
      <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
        <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-5">
          <DeployVariablesCard slug={slug} />
          <SecretsCard slug={slug} />
          <Card className="gap-0 overflow-hidden p-0" aria-labelledby="vr-floor">
            <CardHeader className="flex-col items-start gap-0.5 border-b border-divider">
              <CardTitle id="vr-floor">Set by Floor</CardTitle>
              <span className="text-[13px] text-muted-foreground">Every deploy gets these. PORT and names starting FLOOR_ are Floor&apos;s own, except FLOOR_CLIENT_ID, FLOOR_CLIENT_SECRET, FLOOR_LOG, FLOOR_LOG_FORMAT and FLOOR_DB_POOL: those are yours to set.</span>
            </CardHeader>
            <dl className="m-0 flex flex-col text-[14px]">
              {SET_BY_FLOOR.map(([n, what]) => (
                <div key={n} className="flex flex-wrap gap-x-4 gap-y-0.5 border-b border-divider px-4 py-2.5 last:border-b-0">
                  <dt className="w-[34%] min-w-[180px] font-mono text-[13px] text-ink">{n}</dt>
                  <dd className="m-0 min-w-0 flex-[1_1_240px] text-muted-foreground">{what(slug)}</dd>
                </div>
              ))}
            </dl>
          </Card>
        </div>
        <aside aria-label="About variables" className="rail">
          <RailSection title="Reading a value for apps">
            <Code>{`let key = cx
    .secret("MAPS_KEY")
    .await?;`}</Code>
            <p className="m-0 mt-2.5 text-[13px] text-muted-foreground">Plain values and secrets read the same way.</p>
          </RailSection>
          <RailSection title="Secrets">
            <p className="m-0 text-muted-foreground">Turn on Secure for keys and passwords. They&apos;re encrypted, and can only be replaced, never shown again.</p>
          </RailSection>
          <RailSection title="From the CLI">
            <Code>{`floor secrets set ${slug || 'sl'} \\
  REPORT_TIMEZONE \\
  --value Asia/Karachi \\
  --plain`}</Code>
          </RailSection>
        </aside>
      </div>
    </div>
  )
}
