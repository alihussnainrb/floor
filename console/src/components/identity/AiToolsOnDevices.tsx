import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { CpuIcon, HistoryIcon, LoaderCircleIcon, RotateCwIcon, SparkleIcon, TerminalIcon, UsersIcon } from 'lucide-react'
import { useState } from 'react'
import type * as React from 'react'
import { Link } from 'react-router'

import { AiToolLogo, aiBrand } from '@/components/brand/AiToolLogos'
import { LoadError } from '@/components/layout/LoadError'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Card, CardDescription, CardTitle } from '@/components/ui/card'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { SkeletonRows } from '@/components/ui/skeleton'
import { Switch } from '@/components/ui/switch'
import { type AiTool, api, type ConnectSettings, errorMessage } from '@/lib/api'
import { paths } from '@/lib/paths'
import { useMe, useSuperAdmin, useTeam } from '@/lib/queries'
import { cn, whenIn } from '@/lib/utils'

const settingsKey = (slug: string) => ['projects', slug, 'connect-settings'] as const

/** `Maya`, `Maya and Omar`, `Maya, Omar and Sara`. */
function listed(names: string[], word = 'and') {
  return names.length < 2 ? (names[0] ?? '') : `${names.slice(0, -1).join(', ')} ${word} ${names.at(-1)}`
}

const forWhom = (t: AiTool) => `${t.name} for ${t.person || t.email}`

/** What turning it on means, in the card and again before turning it on. */
function WhatItMeans({ quiet }: { quiet?: boolean }) {
  const line = (Icon: typeof CpuIcon, text: React.ReactNode) => (
    <li className="flex items-start gap-3">
      <Icon className="mt-[3px] size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
      <span>{text}</span>
    </li>
  )
  return (
    <ul className={cn('m-0 flex list-none flex-col gap-2 rounded-xl border border-border px-3.5 py-3 text-[14px]', quiet ? 'text-muted-foreground' : 'bg-inner text-foreground')}>
      {line(
        SparkleIcon,
        <>
          AI tools with <strong className="font-medium text-heading">Look and change</strong> can run any command, read and change files, open a shell and see the screen on a device.
        </>,
      )}
      {line(CpuIcon, 'Only on devices whose own program allows Floor Connect, as the user that program picked.')}
      {line(HistoryIcon, 'Everything they do is recorded on the device’s page, with the tool and the person it acts for.')}
    </ul>
  )
}

/** The AI tools that can reach this project now, and which of them the switch is about. */
function Tools({ tools, on, name }: { tools: AiTool[]; on: boolean; name: string }) {
  const changers = tools.filter((t) => t.scope === 'write').length
  return (
    <div className="flex flex-col gap-2">
      <h3 className="m-0 text-[13px] font-medium text-muted-foreground">Connected to {name} now</h3>
      <ul className="m-0 flex list-none flex-col gap-2 p-0">
        {tools.map((t) => {
          const brand = aiBrand(t.name, t.hosted)
          return (
            <li key={t.id} className="flex items-center gap-2.5 text-[14px]">
              {brand ? <AiToolLogo brand={brand} className="size-4" /> : <TerminalIcon className="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />}
              <span className="min-w-0 flex-1 truncate">
                <Link to={paths.aiTool(t.id)} className="font-medium text-heading no-underline hover:text-brand">
                  {t.name}
                </Link>
                , for {t.person || t.email}
              </span>
              <span className="shrink-0 text-[13px] text-muted-foreground">{t.scope === 'write' ? 'Look and change' : 'Look only'}</span>
            </li>
          )
        })}
      </ul>
      {on ? (
        <p className="m-0 text-[13px] text-muted-foreground">
          {changers === 0
            ? 'None of them can control devices: they’re all Look only.'
            : changers === tools.length
              ? tools.length === 1
                ? 'It can control devices.'
                : 'All of them can control devices.'
              : `${changers} of them can control devices. Look only tools still can’t.`}
        </p>
      ) : null}
    </div>
  )
}

/** A project's switch for AI tools on its devices: they always read logs and the health check, and
 * control a device only once an owner says so. */
export function AiToolsOnDevices({ slug, name }: { slug: string; name: string }) {
  const qc = useQueryClient()
  const me = useMe()
  const superAdmin = useSuperAdmin()
  const team = useTeam(superAdmin === false)
  const settings = useQuery({ queryKey: settingsKey(slug), queryFn: () => api.connectSettings(slug) })
  const everyone = useQuery({ queryKey: ['ai-tools', 'list', true], queryFn: () => api.aiTools(true) })
  const rules = useQuery({ queryKey: ['ai-tools', 'rules'], queryFn: api.aiToolRules, enabled: superAdmin === false })
  const [asking, setAsking] = useState(false)
  // What it failed to become, while it still isn't.
  const [failed, setFailed] = useState<{ on: boolean; why: string } | null>(null)
  const save = useMutation({
    mutationFn: (on: boolean) => api.setConnectSettings(slug, { ai_tools: on }),
    onMutate: () => setFailed(null),
    onSuccess: (s) => qc.setQueryData(settingsKey(slug), s),
    onError: async (err, on) => {
      // It may have been saved before the answer got lost: ask, rather than guess.
      const now = await qc.fetchQuery({ queryKey: settingsKey(slug), queryFn: () => api.connectSettings(slug), retry: false }).catch(() => null)
      if (now?.ai_tools !== on) setFailed({ on, why: errorMessage(err) })
    },
  })

  const s: ConnectSettings | undefined = settings.data
  // The team's rule holds every tool to looking, whatever it was allowed.
  const heldBack = !!rules.data?.look_only
  const tools = (everyone.data?.tools ?? [])
    .filter((t) => !t.projects || t.projects.includes(slug))
    .map((t): AiTool => (heldBack ? { ...t, scope: 'read' } : t))
  const ready = tools.filter((t) => t.scope === 'write')
  const members = team.data?.members ?? []
  const you = me.data?.kind === 'user' ? me.data.user.email : null
  const by = !s?.changed_by ? null : s.changed_by === you ? 'you' : (members.find((m) => m.email === s.changed_by)?.name ?? s.changed_by)
  const owners = members.filter((m) => m.role === 'owner' && m.status !== 'invited').map((m) => m.name)
  const on = save.isPending ? save.variables : !!s?.ai_tools

  return (
    <>
      {failed ? (
        <Alert tone="danger">
          <p className="m-0 font-medium text-heading">Couldn&apos;t turn it {failed.on ? 'on' : 'off'}</p>
          <p className="m-0 mt-0.5 text-muted-foreground">
            {failed.why.replace(/\.?$/, '.')} {failed.on ? 'It’s still off, so AI tools can’t control devices.' : 'It’s still on, so AI tools can control devices.'}
          </p>
          <Button variant="secondary" size="sm" className="mt-2.5" onClick={() => save.mutate(failed.on)}>
            <RotateCwIcon aria-hidden="true" />
            Try again
          </Button>
        </Alert>
      ) : null}
      <Card aria-labelledby="pa-ai" className="gap-0 overflow-hidden p-0">
        <div className="flex items-center justify-between gap-6 border-b border-divider px-4 py-3">
          <div className="min-w-0">
            <CardTitle id="pa-ai">AI tools on devices</CardTitle>
            <CardDescription className="mt-0.5">For Floor Connect through Floor&apos;s MCP server. Shells from the console and the CLI aren&apos;t affected.</CardDescription>
          </div>
          <Link to={paths.aiTools} className="shrink-0 text-[13.5px] text-muted-foreground no-underline hover:text-ink">
            AI tools
          </Link>
        </div>
        {settings.isLoadingError ? (
          <LoadError error={settings.error} what="this setting" />
        ) : !s ? (
          <SkeletonRows rows={2} />
        ) : (
          <>
            <div className="flex flex-col gap-4 px-4 py-4">
              <div className="flex flex-wrap items-center justify-between gap-x-6 gap-y-3">
                <div className="min-w-0 flex-[1_1_260px]">
                  <div id="ai-control" className="text-[14px] font-medium text-heading">
                    AI tools can control devices
                  </div>
                  <p className="m-0 mt-0.5 text-[13.5px] text-muted-foreground" aria-live="polite">
                    {save.isPending
                      ? save.variables
                        ? 'Turning it on…'
                        : 'Turning it off…'
                      : s.ai_tools
                        ? `On${s.changed_at ? ` since ${whenIn(s.changed_at)}` : ''}${by ? `, turned on by ${by}` : ''}. Reading system logs and the health check works without it.`
                        : 'Off. AI tools can still read system logs and run the health check.'}
                  </p>
                </div>
                <div className="ml-auto flex items-center gap-2.5">
                  {save.isPending ? (
                    <span className="flex items-center gap-2 text-[13px] text-muted-foreground">
                      <LoaderCircleIcon className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
                      Saving…
                    </span>
                  ) : null}
                  <Switch checked={on} disabled={!s.can_change || save.isPending} onCheckedChange={(v) => (v ? setAsking(true) : save.mutate(false))} aria-labelledby="ai-control" />
                </div>
              </div>
              {s.can_change || s.ai_tools ? <WhatItMeans quiet={!s.ai_tools} /> : null}
              {heldBack && s.ai_tools ? (
                <p className="m-0 text-[13.5px] text-muted-foreground">
                  Your team holds every AI tool to Look only, so none of them can control a device. Owners change that in <Link to={paths.aiTools}>AI tools</Link>.
                </p>
              ) : null}
              {tools.length ? <Tools tools={tools} on={s.ai_tools && !heldBack} name={name} /> : null}
            </div>
            {s.can_change ? null : (
              <p className="m-0 border-t border-divider px-4 py-3 text-[13.5px] text-muted-foreground">
                Only team owners can change this{owners.length && team.data?.role !== 'owner' ? `. Ask ${listed(owners.slice(0, 3), 'or')}` : ', signed in to the console'}.
              </p>
            )}
          </>
        )}
      </Card>

      <Dialog open={asking} onOpenChange={setAsking}>
        <DialogContent className="max-w-[520px]">
          <DialogHeader>
            <DialogTitle>Let AI tools control devices?</DialogTitle>
            <DialogDescription>For every device in {name}.</DialogDescription>
          </DialogHeader>
          <WhatItMeans />
          <div className="flex items-start gap-3 rounded-xl border border-border px-3.5 py-3 text-[14px] text-muted-foreground">
            <span aria-hidden="true" className="flex size-7 shrink-0 items-center justify-center rounded-lg bg-muted">
              <UsersIcon className="size-4" />
            </span>
            <p className="m-0 min-w-0 py-[3px]">
              {ready.length === 0
                ? 'No connected AI tool can do it yet.'
                : ready.length > 4
                  ? `${ready.length} connected tools can do it as soon as you turn it on.`
                  : `${ready.length === 1 ? '1 tool' : `${ready.length} tools`} can do it as soon as you turn it on: ${listed(ready.map(forWhom))}.`}{' '}
              You can turn it off here at any time.
            </p>
          </div>
          <DialogFooter>
            <Button variant="secondary" onClick={() => setAsking(false)}>
              Cancel
            </Button>
            <Button
              agentConfirm={`Lets AI tools run commands on every device in ${name}`}
              onClick={() => {
                setAsking(false)
                save.mutate(true)
              }}
            >
              Turn on
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </>
  )
}
