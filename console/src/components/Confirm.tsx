import { createContext, useCallback, useContext, useRef, useState } from 'react'
import type * as React from 'react'

import { ConfirmDialog } from '@/components/ConfirmDialog'

export interface ConfirmOptions {
  title: string
  description: React.ReactNode
  confirmLabel: string
  /** A red button for what can't be undone; teal for wide-impact actions that can. */
  destructive?: boolean
  typeToConfirm?: string
  /** Runs when confirmed; the dialog stays open (and shows the error) if it fails. */
  onConfirm: () => Promise<unknown>
}

type Ask = (o: ConfirmOptions) => Promise<boolean>

const ConfirmContext = createContext<Ask | null>(null)

/** One confirm dialog for the whole console: `const confirm = useConfirm()`. */
export function ConfirmProvider({ children }: { children: React.ReactNode }) {
  const [current, setCurrent] = useState<ConfirmOptions | null>(null)
  const [open, setOpen] = useState(false)
  const settle = useRef<((ok: boolean) => void) | null>(null)
  const done = useRef(false)

  const ask = useCallback<Ask>((o) => {
    // A second confirm replaces the first: the first answers "no" rather than never.
    settle.current?.(false)
    settle.current = null
    done.current = false
    setCurrent(o)
    setOpen(true)
    return new Promise<boolean>((resolve) => {
      settle.current = resolve
    })
  }, [])

  return (
    <ConfirmContext.Provider value={ask}>
      {children}
      {current ? (
        <ConfirmDialog
          open={open}
          onOpenChange={(o) => {
            setOpen(o)
            if (!o) {
              settle.current?.(done.current)
              settle.current = null
            }
          }}
          title={current.title}
          description={current.description}
          confirmLabel={current.confirmLabel}
          destructive={current.destructive ?? true}
          typeToConfirm={current.typeToConfirm}
          onConfirm={async () => {
            await current.onConfirm()
            done.current = true
          }}
        />
      ) : null}
    </ConfirmContext.Provider>
  )
}

export function useConfirm(): Ask {
  const ask = useContext(ConfirmContext)
  if (!ask) throw new Error('useConfirm needs ConfirmProvider')
  return ask
}
