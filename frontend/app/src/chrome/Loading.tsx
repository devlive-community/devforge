import { cn, Spinner } from "@devforge/ui";
import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";

/** What stands where something is still being fetched: the shared mark, and what is under way. */
export function Loading({ children, className }: { children?: ReactNode; className?: string }) {
  const { t } = useTranslation();
  return (
    <span role="status" className={cn("inline-flex max-w-full items-center gap-1.5 text-xs text-fg-muted", className)}>
      <Spinner className="size-3.5" />
      <span className="truncate">{children ?? t("view.loading")}</span>
    </span>
  );
}
