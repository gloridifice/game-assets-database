import type { AnchorHTMLAttributes, ButtonHTMLAttributes, CSSProperties, HTMLAttributes, ReactElement, ReactNode } from 'react'

export interface ButtonProps extends Omit<ButtonHTMLAttributes<HTMLButtonElement>, 'size' | 'disabled'> {
  label: ReactNode
  variant?: 'primary' | 'secondary' | 'ghost' | 'destructive'
  size?: 'sm' | 'md' | 'lg'
  isDisabled?: boolean
  isLoading?: boolean
  isIconOnly?: boolean
  icon?: ReactNode
}
export interface ButtonLinkProps extends Pick<ButtonProps, 'label' | 'variant' | 'size' | 'icon'>, Omit<AnchorHTMLAttributes<HTMLAnchorElement>, 'href'> {
  href: string
}
export function Button(props: ButtonLinkProps): ReactElement
export function Button(props: ButtonProps): ReactElement

export interface BadgeProps extends HTMLAttributes<HTMLSpanElement> {
  label: ReactNode
  variant?: 'neutral' | 'info' | 'success' | 'warning' | 'error' | 'blue' | 'cyan' | 'green' | 'orange' | 'pink' | 'purple' | 'red' | 'teal' | 'yellow'
  icon?: ReactNode
}
export function Badge(props: BadgeProps): ReactElement

export interface CheckboxInputProps {
  label: ReactNode
  description?: ReactNode
  value: boolean
  onChange?: (value: boolean, event: React.ChangeEvent<HTMLInputElement>) => void
  isDisabled?: boolean
  isLabelHidden?: boolean
  className?: string
  style?: CSSProperties
}
export function CheckboxInput(props: CheckboxInputProps): ReactElement
