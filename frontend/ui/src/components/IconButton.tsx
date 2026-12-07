import type { ButtonHTMLAttributes, ReactNode, Ref } from "react";

import { cn } from "../cn.ts";
import { Tooltip } from "./Tooltip.tsx";

const sizes = {
  sm: "size-control-sm",
  md: "size-control-md",
  lg: "size-control-lg",
} as const;

export interface IconButtonProps extends Omit<ButtonHTMLAttributes<HTMLButtonElement>, "children" | "title"> {
  /** What the button does; read by screen readers and shown as a tooltip. */
  label: string;
  icon: ReactNode;
  size?: keyof typeof sizes;
  active?: boolean | undefined;
  /** Hide the tooltip, e.g. when a visible label sits next to the button. */
  noTooltip?: boolean | undefined;
  ref?: Ref<HTMLButtonElement>;
}

export function IconButton({ label, icon, size = "md", active, noTooltip, className, ...props }: IconButtonProps) {
  const button = (
    <button
      type="button"
      aria-label={label}
      aria-pressed={active}
      className={cn(
        "inline-flex shrink-0 cursor-default items-center justify-center rounded-control text-fg-muted outline-none transition-colors duration-150 hover:bg-hover hover:text-fg focus-visible:ring-2 focus-visible:ring-ring active:bg-active disabled:pointer-events-none disabled:opacity-50",
        active && "bg-active text-fg",
        sizes[size],
        className,
      )}
      {...props}
    >
      {icon}
    </button>
  );
  return noTooltip ? button : <Tooltip content={label}>{button}</Tooltip>;
}
