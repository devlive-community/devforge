import { cn } from "../cn.ts";

export interface ProgressProps {
  /** 0–1; `null` while how far is unknown. */
  value: number | null;
  /** Names what progresses, for assistive technology. */
  label: string;
  className?: string | undefined;
}

/** A thin bar showing how far work got, or that it runs when that is unknown. */
export function Progress({ value, label, className }: ProgressProps) {
  const fraction = value === null ? null : Math.min(1, Math.max(0, value));
  return (
    <div
      role="progressbar"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={fraction === null ? undefined : Math.round(fraction * 100)}
      className={cn("relative h-1 w-full overflow-hidden rounded-full bg-active", className)}
    >
      {fraction === null ? (
        <div className="absolute inset-y-0 left-0 w-2/5 animate-indeterminate rounded-full bg-primary" />
      ) : (
        <div className="h-full rounded-full bg-primary transition-[width] duration-200" style={{ width: `${fraction * 100}%` }} />
      )}
    </div>
  );
}
