import { useState } from 'react'

import { site } from '@/components/devices/shared'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Combobox } from '@/components/ui/combobox'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Field, Input } from '@/components/ui/input'
import { Switch } from '@/components/ui/switch'
import { type Camera, errorMessage } from '@/lib/api'
import { useDebounced } from '@/lib/debounce'
import { useCreateCamera, useDevicePage } from '@/lib/queries'

const NAME = /^[a-z0-9][a-z0-9-]{0,62}$/
const STREAM = /^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$/

/** `Gulberg III junction` → `gulberg-iii-junction`. */
function nameFrom(label: string) {
  return label
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+/, '')
    .slice(0, 63)
    .replace(/-+$/, '')
}

/** The next free stream on a device: `cam1`, then `cam2`. */
function nextStream(cameras: Camera[], device: string) {
  const taken = new Set(cameras.filter((c) => c.device === device).map((c) => c.stream))
  let n = 1
  while (taken.has(`cam${n}`)) n += 1
  return `cam${n}`
}

/** Names a camera and the device it's plugged into; the device starts pushing when someone watches. */
export function AddCameraDialog({ slug, cameras, onClose }: { slug: string; cameras: Camera[]; onClose: () => void }) {
  const [finding, setFinding] = useState('')
  const fleet = useDevicePage(slug, { search: useDebounced(finding.trim()), limit: 50 })
  const create = useCreateCamera()
  const [label, setLabel] = useState('')
  const [device, setDevice] = useState('')
  const [stream, setStream] = useState<string | null>(null)
  const [record, setRecord] = useState(false)
  const [days, setDays] = useState('7')
  const [tried, setTried] = useState(false)

  const name = nameFrom(label)
  const path = stream ?? (device ? nextStream(cameras, device) : 'cam1')
  const labelError = !label.trim()
    ? 'Give it a name.'
    : !NAME.test(name)
      ? 'Use at least one letter or digit.'
      : cameras.some((c) => c.name === name)
        ? 'A camera already has this name.'
        : null
  const deviceError = device ? null : 'Pick the device it’s plugged into.'
  const streamError = !STREAM.test(path)
    ? "Letters, digits, '.', '_' and '-'."
    : cameras.some((c) => c.device === device && c.stream === path)
      ? `${device} already sends a camera as ${path}.`
      : null
  const daysError = record && !(Number(days) >= 1 && Number(days) <= 365) ? 'Between 1 and 365 days.' : null

  return (
    <Dialog open onOpenChange={(o) => !o && onClose()}>
      <DialogContent className="max-w-[520px]">
        <DialogHeader>
          <DialogTitle>Add a camera</DialogTitle>
          <DialogDescription>
            The device it’s plugged into sends the video through Floor, and only while someone is watching.
          </DialogDescription>
        </DialogHeader>
        <form
          noValidate
          className="flex flex-col gap-4"
          onSubmit={(e) => {
            e.preventDefault()
            setTried(true)
            if (labelError || deviceError || streamError || daysError) return
            create.mutate(
              {
                slug,
                body: { name, label: label.trim(), device, stream: path, on_demand: true, record, record_days: record ? Number(days) : undefined },
              },
              { onSuccess: onClose },
            )
          }}
        >
          <Field
            label="Name"
            htmlFor="ac-label"
            error={tried ? labelError : null}
            hint={name ? <>Apps ask for it as <span className="font-mono text-[13px]">{name}</span></> : 'Where it looks, so people know which one to open.'}
          >
            <Input id="ac-label" value={label} maxLength={100} autoFocus onChange={(e) => setLabel(e.target.value)} placeholder="Gulberg III junction" />
          </Field>
          <Field label="Device" htmlFor="ac-device" error={tried ? deviceError : fleet.error ? errorMessage(fleet.error) : null}>
            <Combobox
              id="ac-device"
              mono
              value={device}
              onValueChange={setDevice}
              placeholder={fleet.isPending ? 'Loading devices…' : 'Find a device'}
              empty="No device matches."
              invalid={tried && !!deviceError}
              onSearch={setFinding}
              options={(fleet.data?.devices ?? []).map((d) => ({ value: d.hardware_id, label: d.hardware_id, hint: site(d) ?? undefined }))}
            />
          </Field>
          <Field
            label="Stream"
            htmlFor="ac-stream"
            error={tried || stream !== null ? streamError : null}
            hint="What the device calls this camera. Change it only if yours uses another name."
          >
            <Input id="ac-stream" className="font-mono" value={path} onChange={(e) => setStream(e.target.value)} />
          </Field>
          <div className="flex flex-col gap-3 rounded-lg border border-divider px-3.5 py-3">
            <div className="flex items-center justify-between gap-3">
              <label htmlFor="ac-record" className="min-w-0 flex-1 cursor-pointer">
                <span className="block font-medium text-heading">Record all the time</span>
                <span className="block text-[13.5px] text-muted-foreground">Uses the device’s connection around the clock.</span>
              </label>
              <Switch id="ac-record" checked={record} onCheckedChange={setRecord} />
            </div>
            {record ? (
              <span className="flex items-center gap-2 border-t border-divider pt-3 text-[13.5px] text-muted-foreground">
                Keep the last
                <Input
                  aria-label="Days to keep recordings"
                  type="number"
                  min={1}
                  max={365}
                  value={days}
                  aria-invalid={daysError ? true : undefined}
                  onChange={(e) => setDays(e.target.value)}
                  className="w-[68px] py-1.5"
                />
                days
              </span>
            ) : null}
          </div>
          {daysError ? <p className="m-0 text-[14px] text-destructive" role="alert">{daysError}</p> : null}
          {create.error ? <Alert tone="danger">{errorMessage(create.error)}</Alert> : null}
          <DialogFooter>
            <Button variant="secondary" onClick={onClose}>
              Cancel
            </Button>
            <Button type="submit" disabled={create.isPending}>
              {create.isPending ? 'Adding…' : 'Add camera'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}
