import type { HTMLAttributes, ReactNode } from "react";

import { cn } from "../cn.ts";

export interface CardProps extends Omit<HTMLAttributes<HTMLDivElement>, "title"> {
  title?: ReactNode;
  description?: ReactNode;
  actions?: ReactNode;
}

export function Card({ title, description, actions, className, children, ...props }: CardProps) {
  return (
    <div className={cn("rounded-card border border-border bg-surface shadow-card", className)} {...props}>
      {(title || actions) && (
        <div className="flex items-start gap-3 px-4 pt-3">
          <div className="min-w-0 flex-1">
            {title && <div className="text-[13px] font-semibold text-fg">{title}</div>}
            {description && <div className="mt-0.5 text-xs text-fg-muted">{description}</div>}
          </div>
          {actions && <div className="flex shrink-0 items-center gap-1">{actions}</div>}
        </div>
      )}
      <div className="px-4 py-3">{children}</div>
    </div>
  );
}
