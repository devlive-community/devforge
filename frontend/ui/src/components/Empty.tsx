import type { ReactNode } from "react";

import { cn } from "../cn.ts";

export interface EmptyProps {
  icon?: ReactNode;
  title: ReactNode;
  description?: ReactNode;
  /** Usually one primary button. */
  action?: ReactNode;
  className?: string | undefined;
}

/** What an empty area shows: what is missing and how to get it. */
export function Empty({ icon, title, description, action, className }: EmptyProps) {
  return (
    <div className={cn("flex flex-col items-center justify-center gap-2 p-8 text-center", className)}>
      {icon && <div className="mb-1 text-fg-subtle">{icon}</div>}
      <div className="text-sm font-medium text-fg">{title}</div>
      {description && <div className="max-w-sm text-[13px] text-fg-muted">{description}</div>}
      {action && <div className="mt-2">{action}</div>}
    </div>
  );
}
