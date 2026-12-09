import { Button as ButtonPrimitive } from '@ui-sdk/react/button'
import { cva, type VariantProps } from 'class-variance-authority'
import { isValidElement, type ComponentProps, type ReactElement, type ReactNode } from 'react'

import { cn } from '@/lib/utils'

const buttonVariants = cva(
  'inline-flex shrink-0 cursor-pointer items-center justify-center gap-2 whitespace-nowrap rounded-full font-medium transition-colors disabled:pointer-events-none disabled:opacity-50 aria-busy:cursor-progress [&_svg]:pointer-events-none [&_svg]:shrink-0',
  {
    variants: {
      variant: {
        primary: 'bg-primary text-primary-foreground hover:bg-primary-hover',
        secondary: 'border border-border bg-secondary text-secondary-foreground hover:bg-muted',
        ghost: 'text-foreground hover:bg-active',
        danger: 'bg-destructive text-white hover:bg-destructive/90',
        'danger-outline':
          'border border-destructive-border bg-white text-destructive hover:bg-destructive-bg',
      },
      size: {
        default: 'min-h-10 px-[18px]',
        sm: 'min-h-9 px-3.5',
        lg: 'min-h-[46px] px-6 text-[15px] font-medium',
        icon: 'size-9',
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
