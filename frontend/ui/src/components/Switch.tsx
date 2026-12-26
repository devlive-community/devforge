import { useId, type ReactNode } from "react";

import { cn } from "../cn.ts";

export interface SwitchProps {
  checked: boolean;
  onCheckedChange: (checked: boolean) => void;
  /** What it switches, for one named by the text beside it. */
  "aria-label"?: string;
  label?: ReactNode;
  disabled?: boolean | undefined;
  size?: "sm" | "md";
  className?: string | undefined;
}

export function Switch({ checked, onCheckedChange, label, disabled, size = "md", className, "aria-label": name }: SwitchProps) {
  const id = useId();
  const track = size === "sm" ? "h-4 w-7" : "h-5 w-9";
  const thumb = size === "sm" ? "size-3" : "size-4";
  const shift = size === "sm" ? "translate-x-3" : "translate-x-4";
  return (
    <div className={cn("inline-flex items-center gap-2", disabled && "opacity-50", className)}>
      <button
        id={id}
        type="button"
        role="switch"
        aria-checked={checked}
        aria-label={name}
        disabled={disabled}
        onClick={() => onCheckedChange(!checked)}
        className={cn(
          "inline-flex shrink-0 cursor-default items-center rounded-full p-0.5 outline-none transition-colors duration-150 focus-visible:ring-2 focus-visible:ring-ring disabled:pointer-events-none",
          track,
          checked ? "bg-primary" : "bg-border-strong",
        )}
      >
        <span
          className={cn(
            "rounded-full bg-fg-on-primary shadow-card transition-transform duration-150",
            thumb,
            checked && shift,
          )}
        />
      </button>
      {label && (
        <label htmlFor={id} className="text-[13px] text-fg">
          {label}
        </label>
      )}
    </div>
  );
}
