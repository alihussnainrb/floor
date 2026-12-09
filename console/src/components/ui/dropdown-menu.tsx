import {
  Menu as MenuPrimitive,
  MenuContent,
  MenuItem,
  MenuSeparator,
  MenuTrigger,
} from '@ui-sdk/react/menu'
import { isValidElement, type ComponentProps, type ReactElement, type ReactNode } from 'react'

import { cn } from '@/lib/utils'

type ClassName = { className?: string }

/** `asChild`: the one child is the element to render, and keeps its own children. */
function slot(asChild: boolean | undefined, children: ReactNode) {
  if (asChild && isValidElement(children)) {
    const child = children as ReactElement<{ children?: ReactNode }>
    return { render: child, children: child.props.children }
  }
  return { children }
}

/** Designed action menu (UI SDK Menu) in Floor's theme. */
const DropdownMenu = MenuPrimitive

function DropdownMenuTrigger({
  asChild,
  children,
  ...props
}: Omit<ComponentProps<typeof MenuTrigger>, 'children'> & { asChild?: boolean; children?: ReactNode }) {
  return <MenuTrigger {...props} {...slot(asChild, children)} />
}

function DropdownMenuContent({
  className,
  align = 'end',
  sideOffset = 4,
  ...props
}: Omit<ComponentProps<typeof MenuContent>, 'className'> & ClassName) {
  return (
    <MenuContent
      align={align}
      sideOffset={sideOffset}
      className={cn(
        'max-h-(--available-height) min-w-48 origin-(--transform-origin) overflow-x-hidden overflow-y-auto rounded-lg border border-border bg-white p-1 shadow-[0_16px_40px_-16px_rgba(30,38,33,0.22)] outline-none data-open:animate-in data-open:fade-in-0 data-open:zoom-in-95 data-closed:animate-out data-closed:fade-out-0 data-closed:zoom-out-95',
        className,
      )}
      {...props}
    />
  )
}

function DropdownMenuItem({
  className,
  tone = 'default',
  asChild,
  children,
  ...props
}: Omit<ComponentProps<typeof MenuItem>, 'className' | 'children' | 'destructive'> &
  ClassName & { tone?: 'default' | 'danger'; asChild?: boolean; children?: ReactNode }) {
  return (
    <MenuItem
      destructive={tone === 'danger'}
      className={cn(
        'flex cursor-pointer items-center gap-2 rounded-sm px-2.5 py-2 text-[14px] outline-none select-none data-disabled:pointer-events-none data-disabled:opacity-50 [&_svg]:size-4 [&_svg]:shrink-0',
        tone === 'danger'
          ? 'text-destructive data-highlighted:bg-destructive-bg'
          : 'text-heading data-highlighted:bg-accent data-highlighted:text-accent-foreground',
        className,
      )}
      {...props}
      {...slot(asChild, children)}
    />
  )
}

function DropdownMenuSeparator({ className, ...props }: Omit<ComponentProps<typeof MenuSeparator>, 'className'> & ClassName) {
  return <MenuSeparator className={cn('-mx-1 my-1 h-px bg-divider', className)} {...props} />
}

export { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuSeparator, DropdownMenuTrigger }
