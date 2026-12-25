import { Check, Minus } from "lucide-react";
import { useId, type ReactNode } from "react";

import { cn } from "../cn.ts";

export interface CheckboxProps {
  checked: boolean | "mixed";
  onCheckedChange: (checked: boolean) => void;
  label?: ReactNode;
  description?: ReactNode;
  disabled?: boolean | undefined;
  className?: string | undefined;
  id?: string | undefined;
  /** Its name when it has no label. */
  "aria-label"?: string | undefined;
}

export function Checkbox({ checked, onCheckedChange, label, description, disabled, className, id, "aria-label": name }: CheckboxProps) {
  const fallback = useId();
  const boxId = id ?? fallback;
  const on = checked !== false;
  return (
    <div className={cn("flex items-start gap-2", disabled && "opacity-50", className)}>
      <button
        id={boxId}
        type="button"
        role="checkbox"
        aria-label={name}
        aria-checked={checked === "mixed" ? "mixed" : checked}
        disabled={disabled}
        onClick={() => onCheckedChange(checked !== true)}
        className={cn(
          "mt-px inline-flex size-4 shrink-0 cursor-default items-center justify-center rounded-[4px] border outline-none transition-colors duration-150 focus-visible:ring-2 focus-visible:ring-ring disabled:pointer-events-none",
          on ? "border-primary bg-primary text-fg-on-primary" : "border-border-strong bg-surface hover:border-primary",
        )}
      >
        {checked === "mixed" ? <Minus size={12} strokeWidth={3} /> : checked && <Check size={12} strokeWidth={3} />}
      </button>
      {(label || description) && (
        <label htmlFor={boxId} className="grid gap-0.5 text-[13px] leading-[18px] text-fg">
          {label}
          {description && <span className="text-xs text-fg-muted">{description}</span>}
        </label>
      )}
    </div>
  );
}
