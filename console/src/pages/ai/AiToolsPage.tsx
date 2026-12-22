import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { TerminalIcon } from 'lucide-react'
import { useState } from 'react'
import { Link, useNavigate } from 'react-router'

import { ConnectTool } from '@/components/ai/ConnectTool'
import { AiToolLogo, aiBrand } from '@/components/brand/AiToolLogos'
import { useConfirm } from '@/components/Confirm'
import { PageHeader } from '@/components/layout/PageHeader'
import { RailRow, RailSection } from '@/components/layout/Rail'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardHeader, CardTitle } from '@/components/ui/card'
import { SkeletonRows } from '@/components/ui/skeleton'
import { Stat, Stats } from '@/components/ui/stats'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { Switch } from '@/components/ui/switch'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import { toast } from '@/components/ui/toast'
import { type AiTool, api, errorMessage } from '@/lib/api'
import { paths } from '@/lib/paths'
import { useMe, useSettings } from '@/lib/queries'
import { formatAgo, formatDate } from '@/lib/utils'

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
          {tools.length ? (
            <Stats label="AI tools">
              <Stat label="Connected" value={tools.length} foot={everyone ? `In ${team ?? 'Floor'}` : 'Yours'} />
              <Stat label="Calls today" value={calls.toLocaleString()} foot="Through the MCP server" />
              <Stat label="Can change things" value={writers} foot={writers ? 'Look and change' : 'All look only'} />
              <Stat label="Refused today" value={refused} foot={refused ? 'Asked for more than allowed' : 'None'} footTone={refused ? 'warning' : 'muted'} />
            </Stats>
          ) : null}

          <Card aria-labelledby="ai-connected" className="gap-0 overflow-hidden p-0">
            <CardHeader className="border-b border-divider">
              <CardTitle id="ai-connected">Connected</CardTitle>
              <ToggleGroup
                type="single"
                variant="segment"
                size="sm"
                value={everyone ? 'everyone' : 'yours'}
                onValueChange={(v) => v && setEveryone(v === 'everyone')}
                aria-label="Whose tools"
              >
                <ToggleGroupItem value="yours">Yours</ToggleGroupItem>
                <ToggleGroupItem value="everyone">Everyone’s</ToggleGroupItem>
              </ToggleGroup>
            </CardHeader>
            {list.isPending ? (
              <SkeletonRows rows={3} />
            ) : list.error ? (
              <p className="m-0 px-4 py-5 text-[14px] text-destructive" role="alert">
                {errorMessage(list.error)}
              </p>
            ) : tools.length === 0 ? (
              <p className="m-0 px-4 py-5 text-[14px] text-muted-foreground">
                {everyone ? 'Nobody has connected an AI tool yet.' : 'You haven’t connected an AI tool yet.'} Add Floor to yours below: it opens Floor in your
                browser and asks you first.
              </p>
            ) : (
              <Table stackBelow={640} stack="lines" className="text-[14px]">
                <TableHeader>
                  <TableRow>
                    <TableHead>Tool</TableHead>
                    {everyone ? <TableHead>Who</TableHead> : null}
                    <TableHead>Can</TableHead>
                    <TableHead>Projects</TableHead>
                    <TableHead>Last used</TableHead>
                    <TableHead>Until</TableHead>
                    <TableHead>
                      <span className="sr-only">Actions</span>
                    </TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody>
                  {tools.map((t) => (
                    <TableRow
                      key={t.id}
                      onClick={() => navigate(paths.aiTool(t.id))}
                      className="cursor-pointer"
                    >
                      <TableCell>
                        <Link to={paths.aiTool(t.id)} onClick={(e) => e.stopPropagation()} className="block">
                          <ToolName t={t} />
                        </Link>
                      </TableCell>
                      {everyone ? <TableCell className="text-subtle">{t.person || t.email}</TableCell> : null}
                      <TableCell>
                        <AccessBadge scope={t.scope} />
                      </TableCell>
                      <TableCell>{t.projects ? t.projects.join(', ') : 'All projects'}</TableCell>
                      <TableCell className="text-muted-foreground">{t.last_used_at ? formatAgo(t.last_used_at) : 'Not yet'}</TableCell>
                      <TableCell data-minor className="text-muted-foreground">{t.expires_at ? formatDate(t.expires_at) : 'No end'}</TableCell>
                      <TableCell data-actions className="text-right">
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
                      </TableCell>
                    </TableRow>
                  ))}
                </TableBody>
              </Table>
            )}
          </Card>

          <ConnectTool endpoint={endpoint} />
        </div>

        <aside aria-label="About AI tools" className="rail">
          {customer ? (
            <Rules team={team ?? 'Your team'} owner={!!list.data?.owner} />
          ) : (
            <RailSection title="What a tool gets">
              <p className="m-0 text-muted-foreground">
                What you pick when it asks: the projects, look only or look and change, for up to 90 days. Never secret values, and it can&apos;t delete a
                project.
              </p>
            </RailSection>
          )}
          <RailSection title="Tokens" link={{ to: paths.tokens, label: 'Open' }}>
            <p className="m-0 text-muted-foreground">For scripts and CI, make a token instead.</p>
          </RailSection>
        </aside>
      </div>
    </div>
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
    <RailSection title={`${team}’s rules`}>
      <div className="flex flex-col gap-4">
        <dl className="m-0">
          <RailRow label="Can connect">Owners and developers</RailRow>
          <RailRow label="Longest">90 days</RailRow>
        </dl>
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
        {!owner ? <p className="m-0 text-[13px] text-muted-foreground">Only owners change these.</p> : null}
      </div>
    </RailSection>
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
