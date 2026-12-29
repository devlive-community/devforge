// The trace of a session: every request to the model, call and sub agent of its tasks, when each
// was and what it took.

import { Empty, Modal, ScrollArea, Select, cn } from "@devforge/ui";
import { Bot, ListTree, Sparkles, Wrench } from "lucide-react";
import { useMemo, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";

import { duration } from "../tasks/model.ts";
import type { Tokens } from "./agentModel.ts";
import { useAgent } from "./agentStore.ts";
import { useNow } from "./Elapsed.tsx";
import { PaceText, usePaceTexts } from "./Pace.tsx";
import { cachedShare, speedOf } from "./pace.ts";
import { totalsOf, traceOf, type TraceRow } from "./trace.ts";

const ICONS: Record<TraceRow["kind"], ReactNode> = {
  request: <Sparkles size={12} />,
  summary: <Sparkles size={12} />,
  call: <Wrench size={12} />,
  sub: <Bot size={12} />,
};

/** Tenths of a second matter here: most calls take less than one. */
const took = (ms: number) => (ms < 10_000 ? `${(Math.max(0, ms) / 1000).toFixed(1)}s` : duration(ms));

/** The requests among `rows` with their times, as the speed is told from. */
const timed = (rows: readonly TraceRow[]) =>
  rows.flatMap(({ kind, from, to, first, usage }) =>
    (kind === "request" || kind === "summary") && to !== undefined ? [{ ms: to - from, ...(first === undefined ? {} : { first }), ...(usage ? { usage } : {}) }] : [],
  );

const usageIn = (rows: readonly TraceRow[]): Tokens => {
  const sum = (key: keyof Tokens) => rows.reduce((all, row) => all + (row.usage?.[key] ?? 0), 0);
  return { input: sum("input"), output: sum("output"), cacheRead: sum("cacheRead"), cacheWrite: sum("cacheWrite") };
};

export function TraceDialog({ open, onClose }: { open: boolean; onClose: () => void }) {
  const { t, i18n } = useTranslation();
  const texts = usePaceTexts();
  const steps = useAgent((state) => state.steps);
  const tasks = useMemo(() => (open ? traceOf(steps) : []), [open, steps]);
  // The newest, until another is chosen.
  const [chosen, setChosen] = useState<number | null>(null);
  const index = chosen !== null && chosen < tasks.length ? chosen : tasks.length - 1;
  const task = tasks[index];
  const now = useNow(open && task !== undefined && task.to === undefined);
  const short = new Intl.NumberFormat(i18n.language, { notation: "compact", maximumFractionDigits: 1 });
  const clock = new Intl.DateTimeFormat(i18n.language, { dateStyle: "short", timeStyle: "medium" });
  const end = task?.to ?? now;
  const whole = task ? Math.max(1, end - task.from) : 1;
  const totals = task ? totalsOf(task, now) : null;

  return (
    <Modal
      open={open}
      onOpenChange={(next) => {
        if (next) return;
        setChosen(null);
        onClose();
      }}
      title={t("ai.agent.trace.title")}
      description={t("ai.agent.trace.description")}
      closeLabel={t("common.close")}
      size="lg"
    >
      <div className="flex h-[440px] flex-col gap-2">
        {task && totals ? (
          <>
            <div className="flex flex-wrap items-center gap-x-3 gap-y-2 text-xs">
              <div className="w-60 shrink-0">
                <Select
                  size="sm"
                  aria-label={t("ai.agent.trace.task")}
                  value={String(index)}
                  onValueChange={(value: string) => setChosen(Number(value))}
                  options={tasks.map((one, i) => ({ value: String(i), label: t("ai.agent.trace.taskAt", { number: String(i + 1), at: clock.format(one.from) }) }))}
                />
              </div>
              <span className="font-medium text-fg tabular-nums">{took(whole)}</span>
              <span className="basis-full text-fg-muted">
                {t("ai.agent.trace.totals", {
                  requests: totals.requests,
                  waited: took(totals.waited),
                  calls: totals.calls,
                  worked: took(totals.worked),
                  input: short.format(totals.input),
                  output: short.format(totals.output),
                })}
                {" · "}
                <PaceText requests={timed(task.rows)} usage={usageIn(task.rows)} />
              </span>
            </div>
            <ScrollArea className="min-h-0 flex-1 rounded-control border border-border">
              <ul aria-label={t("ai.agent.trace.title")} className="py-1 text-xs">
                {task.rows.map((row, i) => {
                  const cached = row.usage ? cachedShare(row.usage) : null;
                  const speed = speedOf(timed([row]));
                  return (
                  <li key={i} className="flex h-6 items-center gap-2 px-2 hover:bg-hover">
                    <span className="flex min-w-0 flex-1 items-center gap-1.5" style={{ paddingLeft: row.depth * 16 }}>
                      <span role="img" aria-label={t(`ai.agent.trace.kinds.${row.kind}`)} title={t(`ai.agent.trace.kinds.${row.kind}`)} className="shrink-0 text-fg-muted">
                        {ICONS[row.kind]}
                      </span>
                      <span className={cn("max-w-[60%] shrink-0 truncate", row.failed ? "text-danger" : "text-fg")} title={row.name}>
                        {row.kind === "summary" ? t("ai.agent.trace.kinds.summary") : row.name}
                      </span>
                      <span className="min-w-0 truncate font-mono text-fg-muted" title={row.detail}>
                        {row.detail}
                      </span>
                    </span>
                    <span className="w-24 shrink-0 text-right text-fg-muted tabular-nums">
                      {row.usage ? `${short.format(row.usage.input + row.usage.cacheRead + row.usage.cacheWrite)} → ${short.format(row.usage.output)}` : null}
                    </span>
                    <span className="w-10 shrink-0 text-right text-fg-muted tabular-nums" title={t("ai.pace.cachedHint")}>
                      {cached === null ? null : texts.share(cached)}
                    </span>
                    <span className="w-24 shrink-0 text-right text-fg-muted tabular-nums" title={row.first === undefined ? undefined : texts.first(row.first)}>
                      {speed === null ? null : texts.speed(speed)}
                    </span>
                    <span aria-hidden className="relative h-2 w-28 shrink-0 rounded-sm bg-hover">
                      <span
                        className={cn("absolute inset-y-0 min-w-0.5 rounded-sm", row.failed ? "bg-danger" : row.kind === "call" ? "bg-success" : row.kind === "sub" ? "bg-warning" : "bg-primary")}
                        style={{ left: `${((row.from - task.from) / whole) * 100}%`, width: `${(((row.to ?? end) - row.from) / whole) * 100}%` }}
                      />
                    </span>
                    <span className="w-14 shrink-0 text-right text-fg tabular-nums">{took((row.to ?? end) - row.from)}</span>
                  </li>
                  );
                })}
              </ul>
            </ScrollArea>
          </>
        ) : (
          <Empty icon={<ListTree size={24} strokeWidth={1.5} />} title={t("ai.agent.trace.emptyTitle")} description={t("ai.agent.trace.emptyHint")} />
        )}
      </div>
    </Modal>
  );
}
