import { XIcon } from 'lucide-react'
import { Dialog as DialogPrimitive } from 'radix-ui'
import type * as React from 'react'

import { ScrollArea } from '@/components/ui/scroll-area'
import { cn } from '@/lib/utils'

/** A click on a toast isn't a click outside the dialog: it mustn't close it. */
function keepForToasts<E extends { target: EventTarget | null; preventDefault(): void }>(
  handler?: (e: E) => void,
) {
  return (e: E) => {
    if (e.target instanceof Element && e.target.closest('[data-toaster]')) e.preventDefault()
    handler?.(e)
  }
}

const Dialog = DialogPrimitive.Root
const DialogTrigger = DialogPrimitive.Trigger
const DialogClose = DialogPrimitive.Close

function DialogContent({
  className,
  children,
  onInteractOutside,
  onPointerDownOutside,
  ...props
}: React.ComponentProps<typeof DialogPrimitive.Content>) {
  return (
    <DialogPrimitive.Portal>
      <DialogPrimitive.Overlay className="fixed inset-0 z-50 bg-navy/40 data-[state=open]:animate-in data-[state=open]:fade-in-0 data-[state=closed]:animate-out data-[state=closed]:fade-out-0" />
      <DialogPrimitive.Content
        data-slot="dialog-content"
        onInteractOutside={keepForToasts(onInteractOutside)}
        onPointerDownOutside={keepForToasts(onPointerDownOutside)}
        className={cn(
          'fixed top-1/2 left-1/2 z-50 flex w-[calc(100%-2rem)] max-w-lg -translate-x-1/2 -translate-y-1/2 flex-col overflow-hidden rounded-2xl border border-border bg-white shadow-xl data-[state=open]:animate-in data-[state=open]:fade-in-0 data-[state=open]:zoom-in-95 data-[state=closed]:animate-out data-[state=closed]:fade-out-0 data-[state=closed]:zoom-out-95',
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
        <DialogPrimitive.Close className="absolute top-4 right-4 cursor-pointer rounded-sm p-1 text-muted-foreground hover:bg-muted hover:text-heading">
          <XIcon className="size-5" />
          <span className="sr-only">Close</span>
        </DialogPrimitive.Close>
      </DialogPrimitive.Content>
    </DialogPrimitive.Portal>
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
  onInteractOutside,
  onPointerDownOutside,
  ...props
}: React.ComponentProps<typeof DialogPrimitive.Content> & { side?: 'right' | 'bottom'; bodyClassName?: string }) {
  return (
    <DialogPrimitive.Portal>
      <DialogPrimitive.Overlay className="fixed inset-0 z-50 bg-navy/30 data-[state=open]:animate-in data-[state=open]:fade-in-0 data-[state=closed]:animate-out data-[state=closed]:fade-out-0" />
      <DialogPrimitive.Content
        data-slot="sheet-content"
        onInteractOutside={keepForToasts(onInteractOutside)}
        onPointerDownOutside={keepForToasts(onPointerDownOutside)}
        className={cn(
          side === 'right'
            ? 'fixed inset-y-0 right-0 z-50 flex w-full max-w-[480px] flex-col bg-white shadow-[-12px_0_32px_rgba(5,9,25,0.16)] data-[state=open]:animate-in data-[state=open]:slide-in-from-right data-[state=closed]:animate-out data-[state=closed]:slide-out-to-right'
            : 'fixed inset-x-0 bottom-0 z-50 flex flex-col overflow-hidden rounded-t-2xl bg-white shadow-[0_-8px_24px_rgba(16,24,40,0.2)] data-[state=open]:animate-in data-[state=open]:slide-in-from-bottom data-[state=closed]:animate-out data-[state=closed]:slide-out-to-bottom',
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
        <DialogPrimitive.Close className="absolute top-3 right-3 cursor-pointer rounded-sm p-2 text-subtle hover:bg-muted hover:text-heading sm:top-5 sm:right-5">
          <XIcon className="size-5" />
          <span className="sr-only">Close</span>
        </DialogPrimitive.Close>
      </DialogPrimitive.Content>
    </DialogPrimitive.Portal>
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

function DialogTitle({ className, ...props }: React.ComponentProps<typeof DialogPrimitive.Title>) {
  return (
    <DialogPrimitive.Title
      className={cn('m-0 text-xl font-medium text-heading', className)}
      {...props}
    />
  )
}

function DialogDescription({
  className,
  ...props
}: React.ComponentProps<typeof DialogPrimitive.Description>) {
  return <DialogPrimitive.Description className={cn('m-0 text-subtle', className)} {...props} />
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
