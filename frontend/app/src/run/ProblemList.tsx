// What the compiler complained about, on the console's left; choosing one opens its place.

import { ScrollArea } from "@devforge/ui";
import { CircleX, TriangleAlert } from "lucide-react";
import { useEffect } from "react";
import { useTranslation } from "react-i18next";

import { follow, lookUp, useLinks } from "./linkStore.ts";
import { fileName, type Problem } from "./problems.ts";

export function ProblemList({ problems }: { problems: Problem[] }) {
  const { t } = useTranslation();
  const files = useLinks((state) => state.files);
  useEffect(() => lookUp(problems.map(({ target }) => ({ start: 0, end: 0, target }))), [problems, files]);
  const errors = problems.filter((p) => p.severity === "error").length;
  return (
    <div className="flex w-80 shrink-0 flex-col border-r border-border">
      <div className="flex h-8 shrink-0 items-center border-b border-border px-2 text-xs text-fg-muted">
        <span className="truncate">{t("run.problems.summary", { errors, warnings: problems.length - errors })}</span>
      </div>
      <ScrollArea className="min-h-0 flex-1">
        <div role="list" aria-label={t("run.problems.title")} className="py-1">
          {problems.map((problem) => (
            <div key={problem.key} role="listitem">
              <button
                type="button"
                onClick={() => follow(problem.target)}
                className="flex w-full cursor-default items-start gap-1.5 px-2 py-1 text-left text-xs outline-none hover:bg-hover focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset"
              >
                {problem.severity === "error" ? (
                  <CircleX size={14} aria-label={t("run.problems.error")} className="mt-px shrink-0 text-danger" />
                ) : (
                  <TriangleAlert size={14} aria-label={t("run.problems.warning")} className="mt-px shrink-0 text-warning" />
                )}
                <span className="min-w-0 flex-1">
                  <span className="block break-words text-fg">{problem.message}</span>
                  <span className="block truncate text-[11px] text-fg-subtle">
                    {fileName(problem.place)}:{problem.line}
                  </span>
                </span>
              </button>
            </div>
          ))}
        </div>
      </ScrollArea>
    </div>
  );
}
