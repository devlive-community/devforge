// The tests of an execution that runs tests: a tree of suites and tests with how each ended,
// the details of the one chosen (message, expected and actual values, stack trace), and
// running the failed ones again.

import { IconButton, ScrollArea, Spinner, Tooltip, cn } from "@devforge/ui";
import { ChevronDown, ChevronRight, CircleCheck, CircleSlash, CircleX, RotateCcw, Shuffle, TriangleAlert } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";

import { PLAIN } from "./ansi.ts";
import { ConsoleText } from "./ConsoleText.tsx";
import { modeOf, type Execution } from "./model.ts";
import { openTest, run, testEnds, useRun } from "./store.ts";
import { counts, durationText, failedIds, heights, rows, summary, type TestEnd, type TestNode, type TestStatus } from "./tests.ts";

const NO_TESTS: TestNode[] = [];
const NONE: string[] = [];

function StatusIcon({ status }: { status: TestStatus }) {
  const { t } = useTranslation();
  const label = t(`run.tests.status.${status}`);
  switch (status) {
    case "passed":
      return <CircleCheck size={14} aria-label={label} className="shrink-0 text-success" />;
    case "failed":
      return <CircleX size={14} aria-label={label} className="shrink-0 text-danger" />;
    case "skipped":
      return <CircleSlash size={14} aria-label={label} className="shrink-0 text-fg-subtle" />;
    case "aborted":
      return <TriangleAlert size={14} aria-label={label} className="shrink-0 text-warning" />;
    default:
      return <Spinner className="size-3.5" label={label} />;
  }
}

/** The tree and its toolbar, on the console's left. */
export function TestTree({ execution, selected, onSelect }: { execution: Execution; selected: string | null; onSelect: (id: string) => void }) {
  const { t } = useTranslation();
  const nodes = useRun((state) => state.tests[execution.id] ?? NO_TESTS);
  const unsteady = new Set(useRun((state) => state.unsteady[execution.id] ?? NONE));
  const [collapsed, setCollapsed] = useState<Set<string>>(new Set());
  const shown = useMemo(() => rows(nodes, collapsed), [nodes, collapsed]);
  const tally = counts(nodes);
  const failed = failedIds(nodes);
  const toggle = (id: string) =>
    setCollapsed((current) => {
      const next = new Set(current);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });

  return (
    <div className="flex w-72 shrink-0 flex-col border-r border-border">
      <div className="flex h-8 shrink-0 items-center gap-1 border-b border-border px-2">
        <span className="min-w-0 flex-1 truncate text-xs text-fg-muted">
          {tally.total === 0
            ? t("run.tests.none")
            : t("run.tests.summary", { passed: tally.passed, failed: tally.failed + tally.aborted, skipped: tally.skipped, total: tally.total })}
        </span>
        <IconButton
          size="sm"
          label={t("run.tests.rerunFailed")}
          icon={<RotateCcw size={13} />}
          disabled={failed.length === 0 || execution.state === "running" || execution.state === "starting"}
          onClick={() => void run(execution.name, modeOf(execution), failed)}
        />
      </div>
      <ScrollArea className="min-h-0 flex-1">
        <div role="tree" aria-label={t("run.tests.title")} className="py-1">
          {shown.map(({ node, depth, status, hasChildren }) => (
            <div
              key={node.id}
              role="treeitem"
              aria-selected={node.id === selected}
              aria-expanded={hasChildren ? !collapsed.has(node.id) : undefined}
              tabIndex={0}
              onClick={() => onSelect(node.id)}
              onDoubleClick={() => void openTest(execution.id, node)}
              onKeyDown={(event) => {
                if (event.key === "Enter") void openTest(execution.id, node);
                else if (event.key === " ") onSelect(node.id);
                else if (hasChildren && (event.key === "ArrowLeft" || event.key === "ArrowRight")) toggle(node.id);
              }}
              style={{ paddingLeft: 6 + depth * 14 }}
              className={cn(
                "flex h-6 cursor-default items-center gap-1 pr-2 text-xs outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset",
                node.id === selected ? "bg-active text-fg" : "text-fg hover:bg-hover",
              )}
            >
              {hasChildren ? (
                <span
                  className="inline-flex size-4 shrink-0 items-center justify-center text-fg-subtle"
                  onClick={(event) => {
                    event.stopPropagation();
                    toggle(node.id);
                  }}
                >
                  {collapsed.has(node.id) ? <ChevronRight size={12} /> : <ChevronDown size={12} />}
                </span>
              ) : (
                <span className="size-4 shrink-0" />
              )}
              <StatusIcon status={status} />
              <span className="min-w-0 flex-1 truncate">{node.name}</span>
              {unsteady.has(node.id) && (
                <Tooltip content={t("run.tests.unsteady")}>
                  <span role="img" aria-label={t("run.tests.unsteady")} className="inline-flex shrink-0 text-warning">
                    <Shuffle size={12} />
                  </span>
                </Tooltip>
              )}
              <span className="shrink-0 text-[11px] text-fg-subtle">{durationText(node.millis)}</span>
            </div>
          ))}
        </div>
      </ScrollArea>
    </div>
  );
}

/** How the chosen test ended before: a bar for each run, as high as it took long. */
function TestEnds({ execution, node }: { execution: Execution; node: TestNode }) {
  const { t, i18n } = useTranslation();
  const [ends, setEnds] = useState<TestEnd[]>([]);
  // Told when the run has ended and its results are kept.
  const told = useRun((state) => state.unsteady[execution.id]);
  useEffect(() => {
    let wanted = true;
    testEnds(execution.id, node.id).then(
      (found) => wanted && setEnds(found),
      () => wanted && setEnds([]),
    );
    return () => {
      wanted = false;
    };
  }, [execution.id, node.id, told]);
  // One run is no history.
  if (ends.length < 2) return null;
  const { total, failed, usual } = summary(ends);
  const tall = heights(ends);
  const time = new Intl.DateTimeFormat(i18n.language, { dateStyle: "short", timeStyle: "short" });
  return (
    <div className="flex h-8 shrink-0 items-center gap-3 border-b border-border px-3 text-xs text-fg-muted">
      <div role="list" aria-label={t("run.tests.ends")} className="flex h-5 items-end gap-0.5">
        {ends.map((end, at) => {
          const said = [t(`run.tests.status.${end.passed ? "passed" : "failed"}`), durationText(end.millis), time.format(end.ended)].filter(Boolean).join(" · ");
          return (
            <Tooltip key={at} content={said} delay={100}>
              <span role="listitem" aria-label={said} className="flex h-full w-1.5 items-end">
                <span style={{ height: `${(tall[at] ?? 1) * 100}%` }} className={cn("w-full rounded-sm", end.passed ? "bg-success" : "bg-danger")} />
              </span>
            </Tooltip>
          );
        })}
      </div>
      <span className="min-w-0 truncate">
        {t("run.tests.endsSummary", { total, failed })}
        {usual !== null && ` · ${t("run.tests.usual", { time: durationText(usual) })}`}
      </span>
    </div>
  );
}

/** What went wrong in the chosen test, above the console; nothing when it has nothing to say. */
export function TestDetails({ execution, selected }: { execution: Execution; selected: string | null }) {
  const { t } = useTranslation();
  const node = useRun((state) => (selected ? state.tests[execution.id]?.find((n) => n.id === selected) : undefined));
  const said = node?.trace;
  const trace = useMemo(() => (said ? [{ text: said, style: PLAIN }] : null), [said]);
  if (!node) return null;
  const ends = node.kind === "test" && <TestEnds key={node.id} execution={execution} node={node} />;
  if (!node.message && !node.trace) return ends || null;
  return (
    <>
      {ends}
      <div className="max-h-[45%] shrink-0 overflow-auto border-b border-border px-3 py-2 text-xs select-text">
        {node.message && <p className="pb-1.5 font-mono whitespace-pre-wrap text-danger">{node.message}</p>}
        {node.expected !== null && node.actual !== null && (
          <div className="grid grid-cols-2 gap-2 pb-1.5">
            <div className="min-w-0">
              <div className="pb-0.5 text-fg-muted">{t("run.tests.expected")}</div>
              <pre className="rounded-control bg-success-soft p-1.5 font-mono break-all whitespace-pre-wrap text-fg">{node.expected}</pre>
            </div>
            <div className="min-w-0">
              <div className="pb-0.5 text-fg-muted">{t("run.tests.actual")}</div>
              <pre className="rounded-control bg-danger-soft p-1.5 font-mono break-all whitespace-pre-wrap text-fg">{node.actual}</pre>
            </div>
          </div>
        )}
        {trace && (
          <pre className="font-mono break-all whitespace-pre-wrap text-fg-muted">
            <ConsoleText pieces={trace} />
          </pre>
        )}
      </div>
    </>
  );
}
