// How much of each source file the shown run went through, on the console's left; choosing one
// opens it, its lines marked.

import { IconButton, ScrollArea } from "@devforge/ui";
import { X } from "lucide-react";
import { useMemo } from "react";
import { useTranslation } from "react-i18next";

import { openFile } from "../editor/store.ts";
import { coverageRows, shareOf, type CoverageReport } from "./coverage.ts";
import { clearCoverage } from "./coverageStore.ts";

export function CoverageList({ report }: { report: CoverageReport }) {
  const { t } = useTranslation();
  const rows = useMemo(() => coverageRows(report.files), [report]);
  const total = shareOf(report.files);
  return (
    <div className="flex w-72 shrink-0 flex-col border-r border-border">
      <div className="flex h-8 shrink-0 items-center gap-1 border-b border-border pr-1 pl-2 text-xs text-fg-muted">
        <span className="min-w-0 flex-1 truncate">
          {rows.length === 0 ? t("run.coverage.none") : t("run.coverage.summary", { percent: total.percent, ran: total.ran, lines: total.lines })}
        </span>
        <IconButton size="sm" label={t("run.coverage.clear")} icon={<X size={14} />} onClick={() => void clearCoverage()} />
      </div>
      <ScrollArea className="min-h-0 flex-1">
        <div role="list" aria-label={t("run.coverage.title")} className="py-1">
          {rows.map((row) => (
            <div key={row.path} role="listitem">
              <button
                type="button"
                title={row.path}
                onClick={() => void openFile(row.path)}
                className="flex w-full cursor-default items-center gap-2 px-2 py-1 text-left text-xs outline-none hover:bg-hover focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset"
              >
                <span className="min-w-0 flex-1">
                  <span className="block truncate text-fg">{row.name}</span>
                  {row.folder && <span className="block truncate text-[11px] text-fg-subtle">{row.folder}</span>}
                </span>
                <span className="h-1 w-12 shrink-0 overflow-hidden rounded-full bg-danger/40" aria-hidden="true">
                  <span className="block h-full bg-success" style={{ width: `${row.share.percent}%` }} />
                </span>
                <span className="w-9 shrink-0 text-right text-fg-muted tabular-nums">{row.share.percent}%</span>
              </button>
            </div>
          ))}
        </div>
      </ScrollArea>
    </div>
  );
}
