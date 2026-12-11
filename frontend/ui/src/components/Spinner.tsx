import { cn } from "../cn.ts";

/** The shared loading mark for the workbench and plugin UI SDK. */
export function Spinner({ className, label }: { className?: string; label?: string }) {
  return (
    <picture
      role={label ? "status" : undefined}
      aria-label={label}
      aria-hidden={label ? undefined : true}
      className={cn("inline-flex size-4 shrink-0", className)}
    >
      <source media="(prefers-reduced-motion: reduce)" srcSet="/devforge-mark.png" />
      <img src="/devforge-loading.png" alt="" className="block size-full object-contain" />
    </picture>
  );
}
