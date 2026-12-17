import { Button as ButtonPrimitive } from '@ui-sdk/react/button'
import { cva, type VariantProps } from 'class-variance-authority'
import { isValidElement, type ComponentProps, type ReactElement, type ReactNode } from 'react'

import { cn } from '@/lib/utils'

const buttonVariants = cva(
  'inline-flex shrink-0 cursor-pointer items-center justify-center gap-2 whitespace-nowrap rounded-full font-medium transition-[background-color,border-color,color,box-shadow] duration-150 disabled:pointer-events-none disabled:opacity-50 aria-busy:cursor-progress [&_svg]:pointer-events-none [&_svg]:shrink-0 [&_svg:not([class*="size-"])]:size-4',
  {
    variants: {
      variant: {
        primary: 'bg-primary text-primary-foreground shadow-[inset_0_1px_0_rgba(255,255,255,0.18)] hover:bg-primary-hover',
        secondary: 'border border-[color-mix(in_oklab,var(--border)_70%,var(--ink)_8%)] bg-secondary text-secondary-foreground hover:bg-active',
        ghost: 'text-foreground hover:bg-active',
        danger: 'bg-destructive-solid text-white hover:bg-destructive-solid/90',
        'danger-outline':
          'border border-destructive-border bg-transparent text-destructive hover:bg-destructive-bg',
      },
      size: {
        default: 'min-h-9 px-4 text-[13.5px]',
        sm: 'min-h-[30px] px-3 text-[13px]',
        lg: 'min-h-10 px-5 text-[14px] font-medium',
        icon: 'size-8',
      },
    },
    defaultVariants: { variant: 'primary', size: 'default' },
  },
)

type ButtonProps = Omit<ComponentProps<typeof ButtonPrimitive>, 'className'> &
  VariantProps<typeof buttonVariants> & {
    className?: string
    /** The one child is the element to render (a router `<Link>`, an `<a>`): it keeps its own children. */
    asChild?: boolean
    /** What the agent must ask a person before pressing this: `data-agent-confirm`. */
    agentConfirm?: string
  }

/**
 * Floor's button on the UI SDK's Button, so the assistant can see it and press it. A link-shaped
 * button is `asChild` around a link.
 */
function Button({ className, variant, size, asChild = false, agentConfirm, type = 'button', children, ...props }: ButtonProps) {
  const classes = cn(buttonVariants({ variant, size, className }))
  // A red button does what can't be taken back: the assistant asks the operator first.
  const sentence = agentConfirm ?? (variant === 'danger' ? "This can't be undone." : undefined)
  const confirm = sentence ? { 'data-agent-confirm': sentence } : undefined
  if (asChild && isValidElement(children)) {
    const child = children as ReactElement<{ children?: ReactNode }>
    return (
      <ButtonPrimitive {...props} {...confirm} render={child} className={classes}>
        {child.props.children}
      </ButtonPrimitive>
    )
  }
  return (
    <ButtonPrimitive {...props} {...confirm} type={type} className={classes}>
      {children}
    </ButtonPrimitive>
  )
}

export { Button, buttonVariants }
