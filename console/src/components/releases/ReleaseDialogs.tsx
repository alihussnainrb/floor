import { useState } from 'react'
import type * as React from 'react'

import { Button } from '@/components/ui/button'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { Field, Input, Textarea } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import { errorMessage, type Release } from '@/lib/api'
import { useAddSigningKey, useProjects, useRolloutAction, useStartRollout } from '@/lib/queries'
import { useProjectSlug } from '@/lib/scope'

function ErrorLine({ error }: { error: unknown }) {
  if (!error) return null
  return (
    <p className="m-0 text-[13px] text-destructive" role="alert">
      {errorMessage(error)}
    </p>
  )
}

function Code({ children }: { children: React.ReactNode }) {
  return (
    <code className="block rounded-lg bg-navy px-3.5 py-3 font-mono text-[13px] leading-[1.7] break-all whitespace-pre-wrap text-[#E5EAEE]">
      {children}
    </code>
  )
}

/**
 * Releases are signed in CI with a key the console never sees, so uploading is a CLI step;
 * this fills the command in.
 */
export function UploadReleaseDialog({ open, onOpenChange }: { open: boolean; onOpenChange: (o: boolean) => void }) {
  const scoped = useProjectSlug()
  const projects = useProjects()
  const [chosen, setProject] = useState('')
  const project = scoped ?? chosen
  const [target, setTarget] = useState('')
  const [version, setVersion] = useState('')
  const [kind, setKind] = useState('firmware')
  const [channel, setChannel] = useState('stable')
  const p = project || '<project>'
  const t = target.trim() || '<device-type>'
  const v = version.trim() || '<version>'
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-xl">
        <DialogHeader>
          <DialogTitle>Upload a release</DialogTitle>
          <DialogDescription>
            Releases are signed with a private key that stays in your CI secrets, so they're uploaded with the{' '}
            <span className="font-mono">floor</span> CLI. Floor refuses files whose signature doesn't match one of the
            project's signing keys.
          </DialogDescription>
        </DialogHeader>
        <div className="grid grid-cols-[repeat(auto-fit,minmax(160px,1fr))] gap-3">
          {scoped ? null : (
            <Field label="Project" htmlFor="ur-project">
              <Select
                id="ur-project"
                value={project}
                onValueChange={setProject}
                placeholder="Choose"
                options={(projects.data ?? []).map((x) => ({ value: x.slug, label: x.name }))}
              />
            </Field>
          )}
          <Field label="Device type" htmlFor="ur-target">
            <Input id="ur-target" value={target} onChange={(e) => setTarget(e.target.value)} placeholder="sl-gateway" className="font-mono" />
          </Field>
          <Field label="Version" htmlFor="ur-version">
            <Input id="ur-version" value={version} onChange={(e) => setVersion(e.target.value)} placeholder="3.0.12" className="font-mono" />
          </Field>
          <Field label="Kind" htmlFor="ur-kind">
            <Select
              id="ur-kind"
              value={kind}
              onValueChange={setKind}
              options={[
                { value: 'firmware', label: 'Firmware' },
                { value: 'model', label: 'Edge model' },
              ]}
            />
          </Field>
          <Field label="Channel" htmlFor="ur-channel">
            <Select
              id="ur-channel"
              value={channel}
              onValueChange={setChannel}
              options={[
                { value: 'stable', label: 'stable' },
                { value: 'beta', label: 'beta' },
              ]}
            />
          </Field>
        </div>
        <div className="flex flex-col gap-2 text-[13px]">
          <div className="font-semibold text-heading">1. Sign it</div>
          <Code>openssl dgst -sha256 -sign key.pem -out build/app.bin.sig build/app.bin</Code>
          <div className="font-semibold text-heading">2. Upload it</div>
          <Code>
            floor releases upload {p} {t} {v} build/app.bin --sig build/app.bin.sig
            {kind === 'model' ? ' --kind model' : ''}
            {channel === 'beta' ? ' --channel beta' : ''}
          </Code>
          <p className="m-0 text-muted-foreground">It shows up here once uploaded; start its rollout from its page.</p>
        </div>
        <DialogFooter>
          <Button onClick={() => onOpenChange(false)}>Done</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

function parseRings(text: string) {
  const parts = text.split(/[\s,]+/).filter(Boolean)
  const nums = parts.map((p) => Number.parseInt(p.replace('%', ''), 10))
  const ok =
    nums.length > 0 &&
    nums.length <= 10 &&
    nums.every((n) => Number.isFinite(n) && n >= 1 && n <= 100) &&
    nums.every((n, i) => i === 0 || n > (nums[i - 1] ?? 0)) &&
    nums[nums.length - 1] === 100
  return ok ? nums : null
}

export function StartRolloutDialog({
  release,
  open,
  onOpenChange,
}: {
  release: Release
  open: boolean
  onOpenChange: (o: boolean) => void
}) {
  const start = useStartRollout()
  const [rings, setRings] = useState('5, 25, 100')
  const [soak, setSoak] = useState('60')
  const [fail, setFail] = useState('5')
  const [install, setInstall] = useState('15')
  const parsed = parseRings(rings)
  const num = (s: string, min: number, max: number) => {
    const n = Number.parseInt(s, 10)
    return Number.isFinite(n) && n >= min && n <= max ? n : null
  }
  const soakN = num(soak, 0, 10_080)
  const failN = num(fail, 1, 100)
  const installN = num(install, 1, 1440)
  const valid = parsed && soakN !== null && failN !== null && installN !== null

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    if (!valid) return
    try {
      await start.mutateAsync({
        slug: release.project,
        id: release.id,
        body: { rings: parsed, soak_minutes: soakN, fail_percent: failN, install_minutes: installN },
      })
      onOpenChange(false)
    } catch {
      // shown below
    }
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Start rollout</DialogTitle>
          <DialogDescription>
            Every <span className="font-mono">{release.target}</span> device on the {release.channel} channel gets{' '}
            {release.version}, a ring at a time.
          </DialogDescription>
        </DialogHeader>
        <form onSubmit={submit} className="flex flex-col gap-4">
          <Field
            label="Rings"
            htmlFor="sr-rings"
            hint="Share of devices that have it after each ring, ending at 100."
            error={parsed ? null : 'Rising percentages ending at 100, e.g. 5, 25, 100'}
          >
            <Input id="sr-rings" value={rings} onChange={(e) => setRings(e.target.value)} className="font-mono" />
          </Field>
          <div className="grid grid-cols-[repeat(auto-fit,minmax(140px,1fr))] gap-3">
            <Field label="Soak (min)" htmlFor="sr-soak" hint="Wait after each ring" error={soakN === null ? '0 to 10080' : null}>
              <Input id="sr-soak" inputMode="numeric" value={soak} onChange={(e) => setSoak(e.target.value)} />
            </Field>
            <Field label="Pause at (%)" htmlFor="sr-fail" hint="Failed share" error={failN === null ? '1 to 100' : null}>
              <Input id="sr-fail" inputMode="numeric" value={fail} onChange={(e) => setFail(e.target.value)} />
            </Field>
            <Field
              label="Install within (min)"
              htmlFor="sr-install"
              hint="Else it failed"
              error={installN === null ? '1 to 1440' : null}
            >
              <Input id="sr-install" inputMode="numeric" value={install} onChange={(e) => setInstall(e.target.value)} />
            </Field>
          </div>
          <ErrorLine error={start.error} />
          <DialogFooter>
            <Button variant="secondary" onClick={() => onOpenChange(false)}>
              Cancel
            </Button>
            <Button type="submit" disabled={!valid || start.isPending}>
              {start.isPending ? 'Starting…' : 'Start rollout'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

export function PauseRolloutDialog({
  release,
  open,
  onOpenChange,
}: {
  release: Release
  open: boolean
  onOpenChange: (o: boolean) => void
}) {
  const act = useRolloutAction()
  const [reason, setReason] = useState('')
  async function submit(e: React.FormEvent) {
    e.preventDefault()
    try {
      await act.mutateAsync({ slug: release.project, id: release.id, action: 'pause', reason: reason.trim() })
      setReason('')
      onOpenChange(false)
    } catch {
      // shown below
    }
  }
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Pause rollout</DialogTitle>
          <DialogDescription>
            No more devices are offered the update. Devices already installing finish.
          </DialogDescription>
        </DialogHeader>
        <form onSubmit={submit} className="flex flex-col gap-4">
          <Field label="Why" htmlFor="pr-reason" hint="Shown in the timeline.">
            <Input
              id="pr-reason"
              value={reason}
              onChange={(e) => setReason(e.target.value)}
              placeholder="load-shedding in Gulberg, wait"
            />
          </Field>
          <ErrorLine error={act.error} />
          <DialogFooter>
            <Button variant="secondary" onClick={() => onOpenChange(false)}>
              Cancel
            </Button>
            <Button type="submit" disabled={act.isPending}>
              {act.isPending ? 'Pausing…' : 'Pause'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

export function AddSigningKeyDialog({
  project,
  open,
  onOpenChange,
}: {
  project: string
  open: boolean
  onOpenChange: (o: boolean) => void
}) {
  const add = useAddSigningKey()
  const [name, setName] = useState('')
  const [pem, setPem] = useState('')
  const valid = /^[a-z0-9._-]{1,63}$/.test(name.trim()) && pem.includes('BEGIN PUBLIC KEY')

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    if (!valid) return
    try {
      await add.mutateAsync({ slug: project, name: name.trim(), public_key: pem.trim() })
      setName('')
      setPem('')
      onOpenChange(false)
    } catch {
      // shown below
    }
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-xl">
        <DialogHeader>
          <DialogTitle>Add a signing key</DialogTitle>
          <DialogDescription>
            The public half of a P-256 key. Make one with{' '}
            <span className="font-mono">openssl ecparam -name prime256v1 -genkey -noout -out key.pem</span>, then
            paste the output of <span className="font-mono">openssl ec -in key.pem -pubout</span>.
          </DialogDescription>
        </DialogHeader>
        <form onSubmit={submit} className="flex flex-col gap-4">
          <Field label="Name" htmlFor="sk-name" hint="Lower case, e.g. sl-fw-2026.">
            <Input id="sk-name" value={name} onChange={(e) => setName(e.target.value)} className="font-mono" />
          </Field>
          <Field label="Public key (PEM)" htmlFor="sk-pem">
            <Textarea
              id="sk-pem"
              value={pem}
              onChange={(e) => setPem(e.target.value)}
              rows={6}
              className="font-mono text-xs"
              placeholder={'-----BEGIN PUBLIC KEY-----\n…\n-----END PUBLIC KEY-----'}
            />
          </Field>
          <ErrorLine error={add.error} />
          <DialogFooter>
            <Button variant="secondary" onClick={() => onOpenChange(false)}>
              Cancel
            </Button>
            <Button type="submit" disabled={!valid || add.isPending}>
              {add.isPending ? 'Adding…' : 'Add key'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}
