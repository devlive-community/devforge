import { cva, type VariantProps } from "class-variance-authority";
import type { ButtonHTMLAttributes, Ref } from "react";

import { cn } from "../cn.ts";
import { Spinner } from "./Spinner.tsx";

export const buttonVariants = cva(
  "inline-flex shrink-0 cursor-default items-center justify-center rounded-control font-medium whitespace-nowrap outline-none transition-colors duration-150 focus-visible:ring-2 focus-visible:ring-ring disabled:pointer-events-none disabled:opacity-50",
  {
    variants: {
      variant: {
        primary: "bg-primary text-fg-on-primary hover:bg-primary-hover active:bg-primary-hover",
        secondary: "border border-border bg-surface text-fg hover:bg-hover active:bg-active",
        outline: "border border-border-strong bg-transparent text-fg hover:bg-hover active:bg-active",
        ghost: "bg-transparent text-fg-muted hover:bg-hover hover:text-fg active:bg-active",
        danger: "bg-danger text-fg-on-primary hover:bg-danger-hover active:bg-danger-hover",
      },
      size: {
        sm: "h-control-sm gap-1 px-2 text-xs",
        md: "h-control-md gap-1.5 px-3 text-[13px]",
        lg: "h-control-lg gap-2 px-4 text-[13px]",
      },
      block: { true: "w-full" },
    },
    defaultVariants: { variant: "secondary", size: "md" },
  },
);

export interface ButtonProps
  extends ButtonHTMLAttributes<HTMLButtonElement>,
    VariantProps<typeof buttonVariants> {
  loading?: boolean | undefined;
  ref?: Ref<HTMLButtonElement>;
}

export function Button({ className, variant, size, block, loading, disabled, children, ...props }: ButtonProps) {
  return (
    <button
      type="button"
      className={cn(buttonVariants({ variant, size, block }), className)}
      disabled={disabled || loading}
      aria-busy={loading || undefined}
      {...props}
    >
      {loading && (
        <Spinner className={cn("size-3.5", variant === "primary" && "rounded-sm bg-fg-on-primary")} />
      )}
      {children}
    </button>
  );
}
