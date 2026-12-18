import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { KeyRoundIcon, TerminalIcon } from 'lucide-react'
import { useState } from 'react'
import { Link, useNavigate } from 'react-router'

import { AiToolLogo, aiBrand } from '@/components/brand/AiToolLogos'
import { useConfirm } from '@/components/Confirm'
import { CopyBlock } from '@/components/CopyBlock'
import { PageHeader } from '@/components/layout/PageHeader'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Switch } from '@/components/ui/switch'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import { toast } from '@/components/ui/toast'
import { type AiTool, api, errorMessage } from '@/lib/api'
import { paths } from '@/lib/paths'
import { useMe, useSettings } from '@/lib/queries'
import { formatAgo, formatDate } from '@/lib/utils'
import { TOOLS, type Tool, setup } from '@/pages/settings/TokensTab'

export const aiKeys = {
  list: (everyone: boolean) => ['ai-tools', 'list', everyone] as const,
  one: (id: string) => ['ai-tools', 'one', id] as const,
  rules: ['ai-tools', 'rules'] as const,
}

/** The tool's mark and name, with where it runs. */
export function ToolName({ t, size = 'md' }: { t: Pick<AiTool, 'name' | 'hosted' | 'redirect_uri'>; size?: 'md' | 'lg' }) {
  const brand = aiBrand(t.name, t.hosted)
  const box = size === 'lg' ? 'size-12 rounded-xl' : 'size-9 rounded-lg'
  return (
    <span className="flex min-w-0 items-center gap-3">
      <span aria-hidden="true" className={`flex ${box} shrink-0 items-center justify-center border border-border bg-muted text-heading`}>
        {brand ? <AiToolLogo brand={brand} className={size === 'lg' ? 'size-6' : undefined} /> : <TerminalIcon className="size-4" />}
      </span>
      <span className="flex min-w-0 flex-col">
        <span
          className={size === 'lg' ? 'truncate text-[24px] font-semibold tracking-[-0.022em] text-heading' : 'truncate text-[14px] font-medium text-heading'}
        >
          {t.name}
        </span>
        <span className="truncate text-[13px] text-muted-foreground">{t.hosted ? hostOf(t.redirect_uri) : 'On a computer'}</span>
      </span>
    </span>
  )
}

function hostOf(uri: string) {
  try {
    return new URL(uri).host
  } catch {
    return uri
  }
}

export function AccessBadge({ scope }: { scope: AiTool['scope'] }) {
  return scope === 'write' ? <Badge tone="warning">Look and change</Badge> : <Badge tone="neutral">Look only</Badge>
}

export function useDisconnect() {
  const qc = useQueryClient()
  const confirm = useConfirm()
  const m = useMutation({
    mutationFn: api.disconnectAiTool,
    onSuccess: () => qc.invalidateQueries({ queryKey: ['ai-tools'] }),
  })
  return (t: AiTool, after?: () => void) =>
    confirm({
      title: `Disconnect ${t.name}?`,
      description: 'It stops at once: its next call to Floor is refused. Connecting it again takes a new allow.',
      confirmLabel: 'Disconnect',
      destructive: true,
      onConfirm: async () => {
        try {
          await m.mutateAsync(t.id)
          toast.success(`${t.name} is disconnected`)
          after?.()
        } catch (err) {
          toast.error(errorMessage(err))
        }
      },
    })
}

/** Team page: the AI tools connected through Floor's MCP server, how to connect one, and the team's rules. */
export function AiToolsPage() {
  const me = useMe()
  const user = me.data?.kind === 'user' ? me.data.user : null
  const customer = !!user && !user.operator && user.customer
  const [everyone, setEveryone] = useState(false)
  const list = useQuery({ queryKey: aiKeys.list(everyone), queryFn: () => api.aiTools(everyone) })
  const settings = useSettings(!customer)
  const endpoint = ((!customer && settings.data?.public_url) || window.location.origin).replace(/\/$/, '')
  const navigate = useNavigate()
  const disconnect = useDisconnect()
  const tools = list.data?.tools ?? []
  const team = list.data?.team
  const calls = tools.reduce((n, t) => n + t.calls_today, 0)
  const refused = tools.reduce((n, t) => n + t.refused_today, 0)
  const writers = tools.filter((t) => t.scope === 'write').length

  return (
    <div className="flex flex-col gap-6">
      <PageHeader
        title="AI tools"
        description={`AI tools you let use Floor as you, through Floor's MCP server. What they do goes in ${team ? `${team}'s` : "Floor's"} audit log under your name.`}
      />
      <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
        <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-5">
          <Card className="grid gap-0 overflow-hidden p-0 sm:grid-cols-4">
            <Stat label="Connected" value={tools.length} note={everyone ? `In ${team ?? 'Floor'}` : 'Yours'} />
            <Stat label="Calls today" value={calls} note="Through the MCP server" />
            <Stat label="Can change things" value={writers} note="Look and change" />
            <Stat label="Refused today" value={refused} note={refused ? 'Asked for more than allowed' : 'None'} warn={refused > 0} />
          </Card>

          <Card className="gap-0 overflow-hidden p-0">
            <div className="flex flex-wrap items-center justify-between gap-3 border-b border-divider px-5 py-3.5">
              <div>
                <h2 className="m-0 text-[15px] font-medium text-heading">Connected</h2>
                <p className="m-0 text-[13px] text-muted-foreground">A row opens what that tool did.</p>
              </div>
              <ToggleGroup
                type="single"
                variant="segment"
                size="sm"
                value={everyone ? 'everyone' : 'yours'}
                onValueChange={(v) => v && setEveryone(v === 'everyone')}
                aria-label="Whose tools"
              >
                <ToggleGroupItem value="yours">Yours</ToggleGroupItem>
                <ToggleGroupItem value="everyone">{team ? `Everyone in ${team}` : 'Everyone'}</ToggleGroupItem>
              </ToggleGroup>
            </div>
            {list.isPending ? (
              <p className="m-0 px-5 py-8 text-center text-[14px] text-muted-foreground">Loading…</p>
            ) : list.error ? (
              <p className="m-0 px-5 py-8 text-center text-[14px] text-destructive">{errorMessage(list.error)}</p>
            ) : tools.length === 0 ? (
              <div className="flex flex-col items-center gap-1 px-5 py-10 text-center">
                <p className="m-0 text-[15px] font-medium text-heading">No AI tools connected</p>
                <p className="m-0 max-w-[420px] text-[14px] text-muted-foreground">
                  Add Floor's MCP server to your tool below. It opens Floor in your browser to ask you first.
                </p>
              </div>
            ) : (
              <div className="overflow-x-auto">
                <table className="w-full text-left text-[14px]">
                  <thead className="text-[13px] text-muted-foreground">
                    <tr className="border-b border-divider">
                      <th className="px-5 py-2.5 font-medium">Tool</th>
                      {everyone ? <th className="px-3 py-2.5 font-medium">Who</th> : null}
                      <th className="px-3 py-2.5 font-medium">Can</th>
                      <th className="px-3 py-2.5 font-medium">Projects</th>
                      <th className="px-3 py-2.5 font-medium">Last used</th>
                      <th className="px-3 py-2.5 font-medium">Until</th>
                      <th className="px-5 py-2.5" aria-label="Actions" />
                    </tr>
                  </thead>
                  <tbody>
                    {tools.map((t) => (
                      <tr
                        key={t.id}
                        onClick={() => navigate(paths.aiTool(t.id))}
                        className="cursor-pointer border-b border-divider last:border-0 hover:bg-muted/50"
                      >
                        <td className="px-5 py-3">
                          <Link to={paths.aiTool(t.id)} onClick={(e) => e.stopPropagation()} className="block">
                            <ToolName t={t} />
                          </Link>
                        </td>
                        {everyone ? <td className="px-3 py-3 text-subtle">{t.person || t.email}</td> : null}
                        <td className="px-3 py-3">
                          <AccessBadge scope={t.scope} />
                        </td>
                        <td className="px-3 py-3 text-heading">{t.projects ? t.projects.join(', ') : 'All projects'}</td>
                        <td className="px-3 py-3 text-subtle">{t.last_used_at ? formatAgo(t.last_used_at) : 'Not yet'}</td>
                        <td className="px-3 py-3 text-subtle">{t.expires_at ? formatDate(t.expires_at) : 'No end'}</td>
                        <td className="px-5 py-3 text-right">
                          {t.can_disconnect ? (
                            <Button
                              variant="ghost"
                              size="sm"
                              onClick={(e) => {
                                e.stopPropagation()
                                disconnect(t)
                              }}
                            >
                              Disconnect
                            </Button>
                          ) : null}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </Card>

          <ConnectTool endpoint={endpoint} />
        </div>

        <aside className="flex min-w-0 flex-[1_1_260px] flex-col gap-7 text-[14px] lg:max-w-[320px] lg:border-l lg:border-divider lg:pl-8">
          {customer ? (
            <Rules team={team ?? 'Your team'} owner={!!list.data?.owner} />
          ) : (
            <section className="flex flex-col gap-2">
              <h3 className="m-0 text-[12px] font-medium text-faint">What a tool gets</h3>
              <p className="m-0 text-subtle">
                What you pick on the allow page: the projects, look only or look and change, for up to 90 days. Never secret values, and it can't delete a
                project.
              </p>
            </section>
          )}
          <section className="flex flex-col gap-2">
            <h3 className="m-0 text-[12px] font-medium text-faint">Tokens</h3>
            <p className="m-0 text-subtle">For scripts and CI, make a token instead.</p>
            <Button variant="secondary" asChild>
              <Link to={paths.tokens}>
                <KeyRoundIcon className="size-4" aria-hidden="true" />
                Tokens
              </Link>
            </Button>
          </section>
        </aside>
      </div>
    </div>
  )
}

function Stat({ label, value, note, warn }: { label: string; value: number; note: string; warn?: boolean }) {
  return (
    <div className="flex flex-col gap-1 border-divider px-5 py-4 not-last:border-b sm:not-last:border-r sm:not-last:border-b-0">
      <span className="text-[13px] text-muted-foreground">{label}</span>
      <span className="text-[26px] font-semibold tabular-nums text-heading">{value.toLocaleString()}</span>
      <span className={warn ? 'text-[13px] text-warning' : 'text-[13px] text-muted-foreground'}>{note}</span>
    </div>
  )
}

const BRANDS: Partial<Record<Tool, Parameters<typeof AiToolLogo>[0]['brand']>> = {
  claude: 'claude-code',
  codex: 'codex',
  cursor: 'cursor',
  opencode: 'opencode',
  gemini: 'gemini',
  windsurf: 'windsurf',
}

function ConnectTool({ endpoint }: { endpoint: string }) {
  const [tool, setTool] = useState<Tool>('claude')
  const url = `${endpoint}/mcp`
  const s = setup(tool, url)
  return (
    <Card className="gap-0 overflow-hidden p-0">
      <div className="border-b border-divider px-5 py-3.5">
        <h2 className="m-0 text-[15px] font-medium text-heading">Connect a tool</h2>
        <p className="m-0 text-[13px] text-muted-foreground">
          Floor's MCP server is at <span className="font-mono">{url}</span>.
        </p>
      </div>
      <div className="flex flex-col gap-3 px-5 py-4">
        <ToggleGroup
          type="single"
          variant="segment"
          size="sm"
          value={tool}
          onValueChange={(v) => v && setTool(v as Tool)}
          aria-label="Which tool"
          className="flex-wrap"
        >
          {TOOLS.filter((t) => t.id !== 'other').map((t) => {
            const brand = BRANDS[t.id]
            return (
              <ToggleGroupItem key={t.id} value={t.id}>
                {brand ? <AiToolLogo brand={brand} className="size-3.5" /> : null}
                {t.label}
              </ToggleGroupItem>
            )
          })}
        </ToggleGroup>
        <CopyBlock text={s.browser} label="the setup" />
        <p className="m-0 text-[13px] text-muted-foreground">{s.browserNote} Floor opens in your browser and asks you to allow it.</p>
      </div>
    </Card>
  )
}

function Rules({ team, owner }: { team: string; owner: boolean }) {
  const qc = useQueryClient()
  const rules = useQuery({ queryKey: aiKeys.rules, queryFn: api.aiToolRules })
  const save = useMutation({
    mutationFn: api.setAiToolRules,
    onSuccess: (r) => qc.setQueryData(aiKeys.rules, r),
    onError: (err) => toast.error(errorMessage(err)),
  })
  const r = rules.data
  return (
    <section className="flex flex-col gap-4">
      <h3 className="m-0 text-[12px] font-medium text-faint">{team}'s rules</h3>
      <div className="flex flex-col gap-0.5">
        <span className="text-[13px] text-muted-foreground">Who can connect</span>
        <span className="text-heading">Owners and developers</span>
      </div>
      <Rule
        label="Look only for every tool"
        text="Tools can't deploy or change settings, whatever they ask for. Tools connected already are held to it too."
        checked={!!r?.look_only}
        disabled={!owner || !r || save.isPending}
        onChange={(v) => r && save.mutate({ ...r, look_only: v })}
      />
      <Rule
        label="Email owners when someone connects one"
        text="With the tool, what it can do and its projects."
        checked={!!r?.notify}
        disabled={!owner || !r || save.isPending}
        onChange={(v) => r && save.mutate({ ...r, notify: v })}
      />
      <div className="flex flex-col gap-0.5">
        <span className="text-[13px] text-muted-foreground">Longest</span>
        <span className="text-heading">90 days</span>
      </div>
      {!owner ? <p className="m-0 text-[13px] text-muted-foreground">Only owners change these.</p> : null}
    </section>
  )
}

function Rule({
  label,
  text,
  checked,
  disabled,
  onChange,
}: {
  label: string
  text: string
  checked: boolean
  disabled: boolean
  onChange: (v: boolean) => void
}) {
  return (
    <label className="flex items-start justify-between gap-3">
      <span className="flex flex-col gap-0.5">
        <span className="text-heading">{label}</span>
        <span className="text-[13px] text-muted-foreground">{text}</span>
      </span>
      <Switch checked={checked} disabled={disabled} onCheckedChange={onChange} aria-label={label} />
    </label>
  )
}
