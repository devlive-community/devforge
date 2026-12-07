import type { InputHTMLAttributes, ReactNode, Ref } from "react";

import { cn } from "../cn.ts";

export const fieldClass =
  "w-full rounded-control border border-border bg-surface text-fg placeholder:text-fg-subtle outline-none transition-colors duration-150 hover:border-border-strong focus-visible:border-primary focus-visible:ring-2 focus-visible:ring-ring disabled:pointer-events-none disabled:opacity-50 aria-invalid:border-danger aria-invalid:focus-visible:ring-danger-soft";

const sizes = {
  sm: "h-control-sm px-2 text-xs",
  md: "h-control-md px-2.5 text-[13px]",
  lg: "h-control-lg px-3 text-[13px]",
} as const;

export interface InputProps
  extends Omit<InputHTMLAttributes<HTMLInputElement>, "size" | "value" | "defaultValue" | "type"> {
  value?: string | undefined;
  defaultValue?: string | undefined;
  onValueChange?: (value: string) => void;
  size?: keyof typeof sizes;
  invalid?: boolean | undefined;
  /** An icon inside the field, before the text. */
  leading?: ReactNode;
  type?: "text" | "search" | "password" | "email" | "url";
  ref?: Ref<HTMLInputElement>;
}

export function Input({
  value,
  defaultValue,
  onValueChange,
  onChange,
  size = "md",
  invalid,
  leading,
  className,
  type = "text",
  ...props
}: InputProps) {
  const input = (
    <input
      type={type}
      value={value}
      defaultValue={defaultValue}
      aria-invalid={invalid || undefined}
      spellCheck={false}
      autoComplete="off"
      onChange={(event) => {
        onChange?.(event);
        onValueChange?.(event.target.value);
      }}
      className={cn(fieldClass, sizes[size], leading !== undefined && "pl-7", leading === undefined && className)}
      {...props}
    />
  );
  if (leading === undefined) return input;
  return (
    <div className={cn("relative w-full", className)}>
      <span className="pointer-events-none absolute inset-y-0 left-2 flex items-center text-fg-subtle">{leading}</span>
      {input}
    </div>
  );
}
