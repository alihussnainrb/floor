import { CheckIcon, CopyIcon } from 'lucide-react'
import { useState } from 'react'
import type * as React from 'react'

import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { Field, Input } from '@/components/ui/input'
import { ScrollArea } from '@/components/ui/scroll-area'
import { Select } from '@/components/ui/select'
import { errorMessage } from '@/lib/api'
import { useCreateClaimCodes, useProjects } from '@/lib/queries'
import { useProjectSlug } from '@/lib/scope'

export function ClaimCodesDialog({
  open,
  onOpenChange,
  group,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  /** A claim-code enrollment group: its codes let devices into it. */
  group?: { id: string; name: string }
}) {
  const scoped = useProjectSlug()
  const projects = useProjects()
  const create = useCreateClaimCodes()
  const [chosen, setProject] = useState('')
  const project = scoped ?? chosen
  const [count, setCount] = useState('10')
  const [label, setLabel] = useState('')
  const [autoApprove, setAutoApprove] = useState(true)
  const [codes, setCodes] = useState<string[] | null>(null)
  const [copied, setCopied] = useState(false)
  const n = Number(count)
  const countError = Number.isInteger(n) && n >= 1 && n <= 500 ? null : 'Between 1 and 500.'
  const projectError = project ? null : 'Pick a project.'

  function close(o: boolean) {
    onOpenChange(o)
    if (!o) {
      setProject('')
      setCount('10')
      setLabel('')
      setAutoApprove(true)
      setCodes(null)
      setCopied(false)
      create.reset()
    }
  }

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    if (countError || projectError) return
    const res = await create
      .mutateAsync({
        slug: project,
        body: group
          ? { count: n, label: label.trim(), auto_approve: true, group_id: group.id }
          : { count: n, label: label.trim(), auto_approve: autoApprove },
      })
      .catch(() => null)
    if (res) setCodes(res.codes)
  }

  return (
    <Dialog open={open} onOpenChange={close}>
      <DialogContent className="max-w-[540px]">
        <DialogHeader>
          <DialogTitle>
            {codes ? 'Claim codes created' : group ? `Claim codes for ${group.name}` : 'Pre-register claim codes'}
          </DialogTitle>
          <DialogDescription>
            {codes
              ? "Print these on device labels now. Floor keeps only hashes and can't show them again."
              : group
                ? `Each code lets one device into ${group.name} while the group has slots.`
                : 'Codes for device labels. A device that presents one is recognised, and approved straight away if you choose.'}
          </DialogDescription>
        </DialogHeader>
        {codes ? (
          <>
            <ScrollArea className="rounded-md border border-border bg-background [&>[data-slot=scroll-area-viewport]]:max-h-72">
              <div className="grid grid-cols-2 gap-2 p-3 font-mono text-[13px] text-heading select-all sm:grid-cols-3">
                {codes.map((c) => (
                  <span key={c}>{c}</span>
                ))}
              </div>
            </ScrollArea>
            <DialogFooter>
              <Button
                variant="secondary"
                onClick={async () => {
                  try {
                    await navigator.clipboard.writeText(codes.join('\n'))
                    setCopied(true)
                  } catch {
                    // clipboard blocked: the codes are selectable
                  }
                }}
              >
                {copied ? <CheckIcon className="size-4" /> : <CopyIcon className="size-4" />}
                {copied ? 'Copied' : 'Copy all'}
              </Button>
              <Button onClick={() => close(false)}>Done</Button>
            </DialogFooter>
          </>
        ) : (
          <form onSubmit={submit} className="flex flex-col gap-4" noValidate>
            <div className="grid grid-cols-[repeat(auto-fit,minmax(180px,1fr))] gap-3.5">
              {scoped ? null : (
                <Field label="Project" htmlFor="cc-project">
                  <Select
                    id="cc-project"
                    value={project}
                    onValueChange={setProject}
                    placeholder="Choose…"
                    options={(projects.data ?? []).map((p) => ({ value: p.slug, label: p.name }))}
                  />
                </Field>
              )}
              <Field label="How many" htmlFor="cc-count" error={countError}>
                <Input
                  id="cc-count"
                  inputMode="numeric"
                  value={count}
                  onChange={(e) => setCount(e.target.value.replace(/\D/g, ''))}
                />
              </Field>
            </div>
            <Field label="Label (optional)" htmlFor="cc-label" hint="Shown in Floor, e.g. the batch or site.">
              <Input
                id="cc-label"
                value={label}
                onChange={(e) => setLabel(e.target.value)}
                placeholder="Johar Town gateways, Nov 2026"
              />
            </Field>
            {group ? null : (
            <div className="flex items-start gap-2.5">
              <Checkbox
                id="cc-auto"
                checked={autoApprove}
                onCheckedChange={(c) => setAutoApprove(c === true)}
                className="mt-0.5"
              />
              <label htmlFor="cc-auto" className="cursor-pointer">
                <span className="font-medium text-heading">Let in automatically</span>
                <br />
                <span className="text-[14px] text-muted-foreground">
                  Each code works once. Leave off to check every device by its key fingerprint.
                </span>
              </label>
            </div>
            )}
            {create.error ? (
              <p className="m-0 text-[14px] text-destructive" role="alert">
                {errorMessage(create.error)}
              </p>
            ) : null}
            <DialogFooter>
              <Button variant="secondary" onClick={() => close(false)}>
                Cancel
              </Button>
              <Button type="submit" disabled={create.isPending || !project}>
                {create.isPending ? 'Creating…' : 'Create codes'}
              </Button>
            </DialogFooter>
          </form>
        )}
      </DialogContent>
    </Dialog>
  )
}
