import { cn } from "../cn.ts";

/** A key or key combination, e.g. `["⌘", "K"]`. */
export function Kbd({ keys, className }: { keys: readonly string[]; className?: string }) {
  return (
    <span className={cn("inline-flex items-center gap-0.5", className)}>
      {keys.map((key, index) => (
        <kbd
          key={`${key}-${index}`}
          className="inline-flex h-[18px] min-w-[18px] items-center justify-center rounded-[4px] border border-border bg-surface-2 px-1 font-sans text-[11px] text-fg-muted"
        >
          {key}
        </kbd>
      ))}
    </span>
  );
}
