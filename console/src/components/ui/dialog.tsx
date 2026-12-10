import {
  Dialog as DialogPrimitive,
  DialogBackdrop,
  DialogClose as DialogClosePrimitive,
  DialogContent as DialogContentPrimitive,
  DialogDescription as DialogDescriptionPrimitive,
  DialogTitle as DialogTitlePrimitive,
  DialogTrigger as DialogTriggerPrimitive,
} from '@ui-sdk/react/dialog'
import { XIcon } from 'lucide-react'
import type * as React from 'react'

import { ScrollArea } from '@/components/ui/scroll-area'
import { cn } from '@/lib/utils'

type ClassName = { className?: string }

// A toast stays usable over a dialog, and a press on it isn't a press outside the dialog.
const TOASTS = ['[data-toaster]']

function Dialog(props: React.ComponentProps<typeof DialogPrimitive>) {
  return <DialogPrimitive persistentElements={TOASTS} {...props} />
}
const DialogTrigger = DialogTriggerPrimitive
const DialogClose = DialogClosePrimitive

function DialogContent({
  className,
  children,
  ...props
}: Omit<React.ComponentProps<typeof DialogContentPrimitive>, 'className' | 'children'> & ClassName & { children?: React.ReactNode }) {
  return (
    <>
      <DialogBackdrop className="fixed inset-0 z-50 bg-black/55 data-open:animate-in data-open:fade-in-0 data-closed:animate-out data-closed:fade-out-0 data-closed:fill-mode-forwards" />
      <DialogContentPrimitive
        className={cn(
          'fixed top-1/2 left-1/2 z-50 flex w-[calc(100%-2rem)] max-w-lg -translate-x-1/2 -translate-y-1/2 flex-col overflow-hidden rounded-2xl border border-border bg-popover p-0 shadow-float outline-none data-open:animate-in data-open:fade-in-0 data-open:zoom-in-95 data-closed:animate-out data-closed:fade-out-0 data-closed:zoom-out-95 data-closed:fill-mode-forwards',
          className,
        )}
        {...props}
      >
        {/* A tall dialog scrolls in a ScrollArea; the close button stays put above it. */}
        <ScrollArea className="[&>[data-slot=scroll-area-viewport]]:max-h-[calc(100dvh-2rem-2px)]">
          <div data-slot="dialog-body" className="flex flex-col gap-5 p-6">
            {children}
          </div>
        </ScrollArea>
        <DialogClosePrimitive className="absolute top-4 right-4 cursor-pointer rounded-sm p-1 text-muted-foreground hover:bg-muted hover:text-heading">
          <XIcon className="size-5" aria-hidden="true" />
          <span className="sr-only">Close</span>
        </DialogClosePrimitive>
      </DialogContentPrimitive>
    </>
  )
}

/**
 * A dialog that slides in from the right edge, full height (the design's side sheets), or up
 * from the bottom (a row's detail on a phone). `className` sizes the sheet; `bodyClassName`
 * lays out what's in it (its padding and gap; `h-full` for content that scrolls itself).
 */
function SheetContent({
  className,
  bodyClassName,
  children,
  side = 'right',
  backdrop = true,
  ...props
}: Omit<React.ComponentProps<typeof DialogContentPrimitive>, 'className' | 'children'> &
  ClassName & { side?: 'right' | 'bottom'; bodyClassName?: string; children?: React.ReactNode; backdrop?: boolean }) {
  return (
    <>
      {backdrop ? (
        <DialogBackdrop className="fixed inset-0 z-50 bg-black/45 transition-opacity duration-200 data-ending-style:opacity-0 data-starting-style:opacity-0" />
      ) : null}
      <DialogContentPrimitive
        data-side={side}
        className={cn(
          side === 'right'
            ? 'fixed inset-y-0 right-0 left-auto z-50 m-0 flex h-full max-h-none w-full max-w-[480px] flex-col border-0 border-l border-border bg-popover p-0 shadow-float outline-none transition duration-200 data-ending-style:translate-x-full data-starting-style:translate-x-full'
            : 'fixed inset-x-0 bottom-0 top-auto z-50 m-0 flex max-h-none w-full max-w-none flex-col overflow-hidden rounded-t-2xl border-0 border-t border-border bg-popover p-0 shadow-float outline-none transition duration-200 data-ending-style:translate-y-full data-starting-style:translate-y-full',
          className,
        )}
        {...props}
      >
        <ScrollArea
          className={
            side === 'right'
              ? // The body can fill the sheet: the viewport's content box is its full height.
                'min-h-0 flex-1 [&>[data-slot=scroll-area-viewport]>div]:h-full'
              : '[&>[data-slot=scroll-area-viewport]]:max-h-[85dvh]'
          }
        >
          <div
            data-slot="sheet-body"
            className={cn(
              side === 'right' ? 'flex min-h-full flex-col gap-5 p-6' : 'flex flex-col gap-4 px-5 pt-3 pb-6',
              bodyClassName,
            )}
          >
            {side === 'bottom' ? (
              <span aria-hidden="true" className="h-1 w-10 shrink-0 self-center rounded-full bg-border" />
            ) : null}
            {children}
          </div>
        </ScrollArea>
        <DialogClosePrimitive className="absolute top-3 right-3 cursor-pointer rounded-sm p-2 text-subtle hover:bg-muted hover:text-heading sm:top-5 sm:right-5">
          <XIcon className="size-5" aria-hidden="true" />
          <span className="sr-only">Close</span>
        </DialogClosePrimitive>
      </DialogContentPrimitive>
    </>
  )
}

function DialogHeader({ className, ...props }: React.ComponentProps<'div'>) {
  return <div className={cn('flex flex-col gap-1.5 pr-8', className)} {...props} />
}

function DialogFooter({ className, ...props }: React.ComponentProps<'div'>) {
  return (
    <div className={cn('flex flex-wrap justify-end gap-2.5 pt-1', className)} {...props} />
  )
}

function DialogTitle({ className, ...props }: Omit<React.ComponentProps<typeof DialogTitlePrimitive>, 'className'> & ClassName) {
  return <DialogTitlePrimitive className={cn('m-0 text-[18px] font-semibold tracking-[-0.02em] text-heading', className)} {...props} />
}

function DialogDescription({
  className,
  ...props
}: Omit<React.ComponentProps<typeof DialogDescriptionPrimitive>, 'className'> & ClassName) {
  return <DialogDescriptionPrimitive className={cn('m-0 text-subtle', className)} {...props} />
}

export {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
  SheetContent,
}
