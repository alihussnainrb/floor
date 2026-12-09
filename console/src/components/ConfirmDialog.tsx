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
import { Field, Input } from '@/components/ui/input'
import { errorMessage } from '@/lib/api'

/**
 * Confirmation for destructive actions. With `typeToConfirm`, the user must type that text
 * (e.g. the project slug) before the button enables.
 */
export function ConfirmDialog({
  open,
  onOpenChange,
  title,
  description,
  confirmLabel,
  typeToConfirm,
  onConfirm,
  destructive = true,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  title: string
  description: React.ReactNode
  confirmLabel: string
  typeToConfirm?: string
  onConfirm: () => Promise<unknown>
  /** A red button; false for actions that undo nothing (promote, serve again). */
  destructive?: boolean
}) {
  const [typed, setTyped] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const ready = !typeToConfirm || typed === typeToConfirm

  function close(o: boolean) {
    onOpenChange(o)
    if (!o) {
      setTyped('')
      setError(null)
    }
  }

  async function confirm(e: React.FormEvent) {
    e.preventDefault()
    if (!ready) return
    setBusy(true)
    setError(null)
    try {
      await onConfirm()
      close(false)
    } catch (err) {
      setError(errorMessage(err))
    } finally {
      setBusy(false)
    }
  }

  return (
    <Dialog open={open} onOpenChange={close}>
      {/* The assistant may fill this in, but a person presses the button: it can't be undone. */}
      <DialogContent {...(destructive ? { 'data-agent-confirm': title } : {})}>
        <DialogHeader>
          <DialogTitle>{title}</DialogTitle>
          <DialogDescription render={<div />}>{description}</DialogDescription>
        </DialogHeader>
        <form onSubmit={confirm} className="flex flex-col gap-4">
          {typeToConfirm ? (
            <Field label={`Type ${typeToConfirm} to confirm`} htmlFor="confirm-text">
              <Input
                id="confirm-text"
                value={typed}
                onChange={(e) => setTyped(e.target.value)}
                className="font-mono"
                autoComplete="off"
                autoFocus
              />
            </Field>
          ) : null}
          {error ? (
            <p className="m-0 text-[14px] text-destructive" role="alert">
              {error}
            </p>
          ) : null}
          <DialogFooter>
            <Button variant="secondary" onClick={() => close(false)}>
              Cancel
            </Button>
            <Button type="submit" variant={destructive ? 'danger' : 'primary'} disabled={!ready || busy}>
              {busy ? 'Working…' : confirmLabel}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}
