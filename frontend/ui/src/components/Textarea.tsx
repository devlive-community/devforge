import type { Ref, TextareaHTMLAttributes } from "react";

import { cn } from "../cn.ts";
import { fieldClass } from "./Input.tsx";

export interface TextareaProps extends Omit<TextareaHTMLAttributes<HTMLTextAreaElement>, "value" | "defaultValue"> {
  value?: string | undefined;
  defaultValue?: string | undefined;
  onValueChange?: (value: string) => void;
  invalid?: boolean | undefined;
  /** Use the monospace font, e.g. for code or arguments. */
  mono?: boolean | undefined;
  ref?: Ref<HTMLTextAreaElement>;
}

export function Textarea({ onValueChange, onChange, invalid, mono, className, rows = 4, ...props }: TextareaProps) {
  return (
    <textarea
      rows={rows}
      spellCheck={false}
      aria-invalid={invalid || undefined}
      onChange={(event) => {
        onChange?.(event);
        onValueChange?.(event.target.value);
      }}
      className={cn(fieldClass, "resize-y px-2.5 py-1.5 text-[13px] leading-5", mono && "font-mono text-xs", className)}
      {...props}
    />
  );
}
