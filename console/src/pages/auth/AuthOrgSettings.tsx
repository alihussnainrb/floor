import { BookOpenIcon, ClockIcon } from 'lucide-react'

import { LoadErrorPage } from '@/components/layout/LoadError'
import { PageHeader } from '@/components/layout/PageHeader'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import { Switch } from '@/components/ui/switch'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import { PageSkeleton } from '@/components/ui/skeleton'
import { type AuthOrgNoun, type AuthOrgSettings, errorMessage } from '@/lib/api'
import { useAuthOrgStats, useAuthRoles } from '@/lib/queries'
import { useScopedProject } from '@/lib/scope'

import { OrgTabs } from './AuthOrgs'
import { useSettingsDraft } from './draft'
import { JsonBlock, SettingRow } from './orgs-shared'
import { nounOf } from './orgs-words'

/** A number, or no limit when empty. */
function Limit({ id, value, unit, onChange }: { id: string; value: number | null; unit?: string; onChange: (v: number | null) => void }) {
  return (
    <div className="relative w-[150px]">
      <Input
        id={id}
        type="number"
        min={1}
        value={value === null ? '' : String(value)}
        placeholder="Unlimited"
        onChange={(e) => onChange(e.target.value === '' ? null : Math.max(1, Number(e.target.value)))}
        className={unit && value !== null ? 'pr-12' : undefined}
      />
      {unit && value !== null ? (
        <span className="pointer-events-none absolute top-1/2 right-3 -translate-y-1/2 text-[12.5px] text-faint">{unit}</span>
      ) : null}
    </div>
  )
}

/** Auth › Organizations › Settings: how organizations work in the project. */
export function AuthOrgSettings() {
  const { project, loading } = useScopedProject()
  const slug = project?.slug ?? ''
  const d = useSettingsDraft(slug)
  const roles = useAuthRoles(slug)
  const stats = useAuthOrgStats(slug)
  if (loading || !project) return <PageSkeleton />
  if (d.saved.isLoadingError) return <LoadErrorPage title="Organization settings" error={d.saved.error} what="the settings" />
  const s = d.current
  if (!s) return <PageSkeleton />
  const o = s.orgs
  const noun = nounOf(o)
  const set = (f: (x: AuthOrgSettings) => void) => d.change((x) => (f(x.orgs), x))
  const changes = d.dirty && d.saved.data ? Object.keys(o).filter((k) => JSON.stringify(o[k as keyof AuthOrgSettings]) !== JSON.stringify(d.saved.data?.orgs[k as keyof AuthOrgSettings])).length + (s.invite_days !== d.saved.data.invite_days ? 1 : 0) : 0
  const roleOptions = (roles.data?.roles ?? []).map((r) => ({ value: r.key, label: r.key }))
  const creatorPerms = roles.data?.roles.find((r) => r.key === o.creator_role)?.permissions ?? []
  const example = {
    sub: '0193f1…',
    org: o.on ? 'lahore-municipal' : null,
    ...(o.on
      ? {
          org_id: '0194a7…',
          org_role: o.default_role,
          org_permissions: roles.data?.roles.find((r) => r.key === o.default_role)?.permissions.slice(0, 4) ?? [],
        }
      : {}),
  }

  return (
    <>
      <PageHeader
        title={noun.Many}
        description={`How ${noun.many} work in ${project.name}.`}
        actions={
          <Button variant="secondary" asChild>
            <a href="https://github.com/alihussnainrb/floor/blob/main/docs/auth.md#organizations" target="_blank" rel="noreferrer">
              <BookOpenIcon className="size-4" aria-hidden="true" />
              Read about {noun.many}
            </a>
          </Button>
        }
      />
      <OrgTabs slug={slug} total={stats.data?.orgs} many={noun.Many} />
      {d.put.error ? (
        <p className="m-0 text-destructive" role="alert">
          {errorMessage(d.put.error)}
        </p>
      ) : null}

      <div className="flex flex-wrap items-start gap-4">
        <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-4">
          <Card className="p-0">
            <CardHeader className="border-b border-divider">
              <CardTitle>{noun.Many}</CardTitle>
            </CardHeader>
            <SettingRow
              title={`Turn on ${noun.many}`}
              htmlFor="aos-on"
              body="People can belong to several and switch between them. Off hides them from the auth API and tokens; nothing is deleted."
            >
              <Switch id="aos-on" checked={o.on} onCheckedChange={(v) => set((x) => void (x.on = v === true))} />
            </SettingRow>
            <SettingRow title="Call them" body="What your app and Floor's messages call them. The API always says orgs.">
              <ToggleGroup type="single" variant="segment" aria-label="Call them" value={o.noun} onValueChange={(v) => v && set((x) => void (x.noun = v as AuthOrgNoun))}>
                <ToggleGroupItem value="organization">Organization</ToggleGroupItem>
                <ToggleGroupItem value="team">Team</ToggleGroupItem>
                <ToggleGroupItem value="workspace">Workspace</ToggleGroupItem>
                <ToggleGroupItem value="company">Company</ToggleGroupItem>
              </ToggleGroup>
            </SettingRow>
            <SettingRow title="Who can make one" body="Signed-in people make their own from your app, or only your backend and this console do.">
              <ToggleGroup
                type="single"
                variant="segment"
                aria-label="Who can make one"
                value={o.allow_create ? 'anyone' : 'backend'}
                onValueChange={(v) => v && set((x) => void (x.allow_create = v === 'anyone'))}
              >
                <ToggleGroupItem value="anyone">Anyone signed in</ToggleGroupItem>
                <ToggleGroupItem value="backend">Backend and console</ToggleGroupItem>
              </ToggleGroup>
            </SettingRow>
            {o.allow_create ? (
              <SettingRow title={`${noun.Many} per person`} htmlFor="aos-max-created" body="How many one person may make. They can still be invited to more.">
                <Limit id="aos-max-created" value={o.max_created} unit="each" onChange={(v) => set((x) => void (x.max_created = v))} />
              </SettingRow>
            ) : null}
            <SettingRow title={`Members per ${noun.one}`} htmlFor="aos-max-members" body={`Invitations and domain joins stop at this many. ${noun.A}'s own limit wins.`}>
              <Limit id="aos-max-members" value={o.max_members} onChange={(v) => set((x) => void (x.max_members = v))} />
            </SettingRow>
            <SettingRow
              title="Everyone must be in one"
              htmlFor="aos-required"
              body={`A signed-in person with no ${noun.one} is asked to make or pick one first: their token says "pending": "choose_org".`}
            >
              <Switch id="aos-required" checked={o.required} onCheckedChange={(v) => set((x) => void (x.required = v === true))} />
            </SettingRow>
            {d.dirty ? (
              <div className="flex flex-wrap items-center gap-3 border-t border-divider bg-[color-mix(in_oklab,var(--ink)_2%,transparent)] px-4 py-2.5">
                <ClockIcon className="size-4 text-faint" aria-hidden="true" />
                <span className="flex-1 text-[13px] text-muted-foreground">
                  {changes === 1 ? '1 unsaved change' : `${changes || 'Some'} unsaved changes`}
                </span>
                <Button variant="secondary" size="sm" onClick={d.discard}>
                  Discard
                </Button>
                <Button size="sm" onClick={() => void d.save().catch(() => null)} disabled={d.put.isPending}>
                  {d.put.isPending ? 'Saving…' : 'Save'}
                </Button>
              </div>
            ) : null}
          </Card>

          <Card className="p-0">
            <CardHeader className="border-b border-divider">
              <CardTitle>Verified domains</CardTitle>
            </CardHeader>
            <SettingRow
              title={`Let ${noun.many} verify domains`}
              htmlFor="aos-domains"
              body="An admin proves a domain with a code sent to an address there. Someone who signs in with a confirmed email at a verified domain can be invited automatically."
            >
              <Switch id="aos-domains" checked={o.domains} onCheckedChange={(v) => set((x) => void (x.domains = v === true))} />
            </SettingRow>
          </Card>
        </div>

        <div className="flex flex-[1_1_320px] flex-col gap-4">
          <Card>
            <CardHeader>
              <CardTitle>Roles for new members</CardTitle>
            </CardHeader>
            <CardContent className="flex flex-col gap-4">
              <div className="flex flex-col gap-1.5">
                <div className="flex items-center justify-between gap-3">
                  <label htmlFor="aos-creator" className="text-[14px] font-medium text-heading">
                    Creator role
                  </label>
                  <Select id="aos-creator" className="w-[160px]" value={o.creator_role} onValueChange={(v) => set((x) => void (x.creator_role = v))} options={roleOptions} />
                </div>
                <span className="text-[12.5px] text-muted-foreground">
                  Whoever makes {noun.a}. It must manage members and delete the {noun.one}
                  {creatorPerms.length && !(creatorPerms.includes('sys:members:manage') && creatorPerms.includes('sys:profile:delete')) ? (
                    <span className="text-warning">: {o.creator_role} can&apos;t yet</span>
                  ) : null}
                  .
                </span>
              </div>
              <div className="flex flex-col gap-1.5 border-t border-divider pt-4">
                <div className="flex items-center justify-between gap-3">
                  <label htmlFor="aos-default" className="text-[14px] font-medium text-heading">
                    Default role
                  </label>
                  <Select id="aos-default" className="w-[160px]" value={o.default_role} onValueChange={(v) => set((x) => void (x.default_role = v))} options={roleOptions} />
                </div>
                <span className="text-[12.5px] text-muted-foreground">Invitations start with it; people joining by a domain get it.</span>
              </div>
              <div className="flex flex-col gap-1.5 border-t border-divider pt-4">
                <div className="flex items-center justify-between gap-3">
                  <label htmlFor="aos-days" className="text-[14px] font-medium text-heading">
                    Invitations last
                  </label>
                  <div className="relative w-[160px]">
                    <Input
                      id="aos-days"
                      type="number"
                      min={1}
                      max={30}
                      value={String(s.invite_days)}
                      className="pr-12"
                      onChange={(e) => d.change((x) => ((x.invite_days = Math.min(30, Math.max(1, Number(e.target.value) || 1))), x))}
                    />
                    <span className="pointer-events-none absolute top-1/2 right-3 -translate-y-1/2 text-[12.5px] text-faint">days</span>
                  </div>
                </div>
                <span className="text-[12.5px] text-muted-foreground">An unused link stops working after this. Project invites share it.</span>
              </div>
            </CardContent>
          </Card>
          <Card>
            <CardHeader>
              <CardTitle>In every session token</CardTitle>
            </CardHeader>
            <CardContent className="flex flex-col gap-2.5">
              <JsonBlock value={example} />
              <span className="text-[12.5px] text-muted-foreground">
                The active {noun.one}, chosen with <code className="font-mono text-[12px]">POST /session/org</code>. A new sign-in starts in the one the person used
                last. Your backend reads it with <code className="font-mono text-[12px]">cx.org_id()</code> and <code className="font-mono text-[12px]">cx.can()</code>.
              </span>
            </CardContent>
          </Card>
        </div>
      </div>
    </>
  )
}
