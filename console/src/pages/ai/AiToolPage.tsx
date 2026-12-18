import { useQuery } from '@tanstack/react-query'
import { useState } from 'react'
import { useNavigate, useParams } from 'react-router'

import { PageHeader } from '@/components/layout/PageHeader'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import { api, errorMessage } from '@/lib/api'
import { usePaneCrumb } from '@/lib/crumb'
import { paths } from '@/lib/paths'
import { formatAgo, formatClock, formatDate } from '@/lib/utils'
import { AccessBadge, ToolName, aiKeys, useDisconnect } from '@/pages/ai/AiToolsPage'

/** One connected AI tool: what it may do, and every call it made (refused ones too). */
export function AiToolPage() {
  const { id = '' } = useParams()
  const tool = useQuery({ queryKey: aiKeys.one(id), queryFn: () => api.aiTool(id), retry: false })
  const [show, setShow] = useState<'all' | 'changes' | 'refused'>('all')
  const navigate = useNavigate()
  const disconnect = useDisconnect()
  usePaneCrumb(tool.data?.name ?? 'AI tool')

  if (tool.isPending) return <p className="m-0 py-10 text-center text-muted-foreground">Loading…</p>
  if (tool.error) return <p className="m-0 py-10 text-center text-destructive">{errorMessage(tool.error)}</p>
  const t = tool.data
  const calls = t.calls.filter((c) => (show === 'refused' ? c.status >= 400 : show === 'changes' ? c.method !== 'GET' : true))

  return (
    <div className="flex flex-col gap-6">
      <PageHeader
        title={<ToolName t={t} size="lg" />}
        actions={
          t.can_disconnect ? (
            <Button variant="danger-outline" onClick={() => disconnect(t, () => navigate(paths.aiTools))}>
              Disconnect
            </Button>
          ) : null
        }
      />
      <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
        <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-5">
          <Card className="gap-0 overflow-hidden p-0">
            <div className="flex flex-wrap items-center justify-between gap-3 border-b border-divider px-5 py-3.5">
              <div>
                <h2 className="m-0 text-[15px] font-medium text-heading">What it did</h2>
                <p className="m-0 text-[13px] text-muted-foreground">Each call through Floor's MCP server, newest first. Kept 30 days.</p>
              </div>
              <ToggleGroup
                type="single"
                variant="segment"
                size="sm"
                value={show}
                onValueChange={(v) => v && setShow(v as typeof show)}
                aria-label="Which calls"
              >
                <ToggleGroupItem value="all">All</ToggleGroupItem>
                <ToggleGroupItem value="changes">Changes</ToggleGroupItem>
                <ToggleGroupItem value="refused">Refused</ToggleGroupItem>
              </ToggleGroup>
            </div>
            {calls.length === 0 ? (
              <p className="m-0 px-5 py-10 text-center text-[14px] text-muted-foreground">{t.calls.length === 0 ? 'No calls yet.' : 'None of these.'}</p>
            ) : (
              <div className="overflow-x-auto">
                <table className="w-full text-left text-[14px]">
                  <thead className="text-[13px] text-muted-foreground">
                    <tr className="border-b border-divider">
                      <th className="px-5 py-2.5 font-medium">Time</th>
                      <th className="px-3 py-2.5 font-medium">Tool call</th>
                      <th className="px-3 py-2.5 font-medium">Request</th>
                      <th className="px-5 py-2.5 font-medium">Answer</th>
                    </tr>
                  </thead>
                  <tbody>
                    {calls.map((c, i) => (
                      <tr key={`${c.at}-${i}`} className="border-b border-divider last:border-0">
                        <td className="px-5 py-2.5 whitespace-nowrap text-subtle tabular-nums">{formatClock(c.at)}</td>
                        <td className="px-3 py-2.5 font-mono text-[13px] text-heading">{c.tool}</td>
                        <td className="max-w-[360px] truncate px-3 py-2.5 font-mono text-[13px] text-subtle">
                          {c.method} {c.path}
                        </td>
                        <td className="px-5 py-2.5">
                          {c.status >= 400 ? (
                            <Badge tone={c.status === 403 ? 'warning' : 'danger'}>
                              {c.status === 403 ? 'Refused' : 'Failed'} {c.status}
                            </Badge>
                          ) : (
                            <Badge tone="neutral">{c.status}</Badge>
                          )}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </Card>
        </div>

        <aside className="flex min-w-0 flex-[1_1_260px] flex-col gap-7 text-[14px] lg:max-w-[320px] lg:border-l lg:border-divider lg:pl-8">
          <section className="flex flex-col gap-3">
            <h3 className="m-0 text-[12px] font-medium text-faint">Access</h3>
            <Item label="Can">
              <AccessBadge scope={t.scope} />
            </Item>
            <Item label="Projects">{t.projects ? t.projects.join(', ') : 'All projects, now and later'}</Item>
            <Item label="Connected by">{t.person || t.email}</Item>
            <Item label="Connected">{formatDate(t.created_at)}</Item>
            <Item label="Last used">{t.last_used_at ? formatAgo(t.last_used_at) : 'Not yet'}</Item>
            <Item label="Until">{t.expires_at ? formatDate(t.expires_at) : 'No end'}</Item>
          </section>
          <section className="flex flex-col gap-2">
            <h3 className="m-0 text-[12px] font-medium text-faint">Never</h3>
            <p className="m-0 text-subtle">It can't read secret values or delete a project. Those need someone in the console.</p>
          </section>
          <section className="flex flex-col gap-2">
            <h3 className="m-0 text-[12px] font-medium text-faint">Client</h3>
            <p className="m-0 font-mono text-[12px] break-all text-subtle">{t.client_id}</p>
            <p className="m-0 text-[13px] text-muted-foreground">
              The tool named itself. Floor checks where answers go{t.hosted ? `: ${t.hosted}'s own address` : ': this computer only'}.
            </p>
          </section>
        </aside>
      </div>
    </div>
  )
}

function Item({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <div className="flex flex-col gap-0.5">
      <span className="text-[13px] text-muted-foreground">{label}</span>
      <span className="text-heading">{children}</span>
    </div>
  )
}
