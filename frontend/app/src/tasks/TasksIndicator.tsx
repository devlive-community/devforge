// The status bar's background tasks entry and the panel it opens: every task with its
// progress, step, log and a way to cancel it, or to start it again once it failed.

import { Button, IconButton, Popover, Progress, ScrollArea, Spinner, cn } from "@devforge/ui";
import { ChevronDown, ChevronRight, CircleCheck, CircleSlash, CircleX, Clock, ListChecks, RotateCw, X } from "lucide-react";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";

import { pluginErrorMessage } from "../errors.ts";
import { pluginText } from "../i18n.ts";
import { duration, isActive, summary, type LogLine, type TaskInfo } from "./model.ts";
import { cancelTask, clearFinished, hideLog, retryTask, showLog, useTasks } from "./store.ts";

/** Re-renders every second while `on`, for running times. */
function useTicking(on: boolean): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!on) return;
    const timer = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, [on]);
  return now;
}

const title = (task: TaskInfo) => pluginText(task.spec.plugin, task.spec.title, task.spec.params);

/** A line of `task`'s log as the user reads it. */
const lineText = (task: TaskInfo, line: LogLine) =>
  line.message ? pluginText(line.message.plugin ?? task.spec.plugin, line.text, line.message.params) : line.text;

function StateIcon({ task }: { task: TaskInfo }) {
  switch (task.state.state) {
    case "queued":
      return <Clock size={13} className="text-fg-subtle" />;
    case "running":
      return <Spinner className="size-3.5" />;
    case "succeeded":
      return <CircleCheck size={13} className="text-success" />;
    case "failed":
      return <CircleX size={13} className="text-danger" />;
    case "cancelled":
      return <CircleSlash size={13} className="text-fg-subtle" />;
  }
}

function TaskRow({ task, now }: { task: TaskInfo; now: number }) {
  const { t } = useTranslation();
  const log = useTasks((state) => state.logs[task.id]);
  const active = isActive(task);
  const end = task.finishedMs ?? now;
  let detail: string;
  switch (task.state.state) {
    case "queued":
      detail = t("tasks.queued");
      break;
    case "running":
      detail = task.step ? pluginText(task.spec.plugin, task.step) : t("tasks.running");
      break;
    case "succeeded":
      detail = t("tasks.succeeded");
      break;
    case "failed":
      detail = pluginErrorMessage(task.spec.plugin, task.state.error);
      break;
    case "cancelled":
      detail = t("tasks.cancelled");
      break;
  }
  return (
    <li className="border-b border-border px-3 py-2 last:border-b-0">
      <div className="flex items-center gap-2">
        <StateIcon task={task} />
        <span className="min-w-0 flex-1 truncate text-[13px] text-fg">{title(task)}</span>
        {task.startedMs !== null && <span className="shrink-0 text-[11px] text-fg-subtle tabular-nums">{duration(end - task.startedMs)}</span>}
        {active && task.spec.cancellable && (
          <IconButton size="sm" label={t("tasks.cancel", { task: title(task) })} icon={<X size={12} />} onClick={() => cancelTask(task.id)} />
        )}
        {task.state.state === "failed" && task.spec.retryable && (
          <IconButton size="sm" label={t("tasks.retry", { task: title(task) })} icon={<RotateCw size={12} />} onClick={() => void retryTask(task.id)} />
        )}
        <IconButton
          size="sm"
          label={log ? t("tasks.hideDetails") : t("tasks.showDetails")}
          icon={log ? <ChevronDown size={13} /> : <ChevronRight size={13} />}
          onClick={() => (log ? hideLog(task.id) : void showLog(task.id))}
        />
      </div>
      {/* A failure is read whole: it wraps, long addresses included. */}
      <p
        className={cn(
          "mt-0.5 pl-5 text-xs",
          task.state.state === "failed" ? "line-clamp-4 text-danger [overflow-wrap:anywhere]" : "truncate text-fg-muted",
        )}
      >
        {detail}
      </p>
      {/* What it does right now, unless the step says it already. */}
      {active && task.last && lineText(task, task.last) !== detail && (
        <p className={cn("mt-0.5 truncate pl-5 text-xs", task.last.level === "error" ? "text-danger" : "text-fg-subtle")}>
          {lineText(task, task.last)}
        </p>
      )}
      {active && <Progress value={task.state.state === "running" ? task.progress : null} label={title(task)} className="mt-1.5 ml-5 w-auto" />}
      {log && <TaskDetails task={task} log={log} />}
    </li>
  );
}

const clock = (ms: number) => new Date(ms).toLocaleTimeString();

/** What a task is: where it comes from, when it ran, how far it got and what it logged. */
function TaskDetails({ task, log }: { task: TaskInfo; log: LogLine[] }) {
  const { t } = useTranslation();
  const box = useRef<HTMLPreElement>(null);
  const following = useRef(true);
  // New lines keep the newest in view, unless the user scrolled up to read.
  useLayoutEffect(() => {
    const node = box.current;
    if (node && following.current) node.scrollTop = node.scrollHeight;
  }, [log.length]);
  const facts: [string, string][] = [[t("tasks.plugin"), task.spec.plugin], [t("tasks.created"), clock(task.createdMs)]];
  if (task.startedMs !== null) facts.push([t("tasks.started"), clock(task.startedMs)]);
  if (task.finishedMs !== null) facts.push([t("tasks.finished"), clock(task.finishedMs)]);
  if (task.state.state === "running" && task.step) facts.push([t("tasks.step"), pluginText(task.spec.plugin, task.step)]);
  if (task.state.state === "running" && task.progress !== null) facts.push([t("tasks.progress"), `${Math.round(task.progress * 100)}%`]);
  return (
    <div className="mt-1.5 ml-5 flex flex-col gap-1.5">
      <dl className="grid grid-cols-[auto_1fr] gap-x-3 gap-y-0.5 text-xs" data-selectable>
        {facts.map(([name, value]) => (
          <div key={name} className="contents">
            <dt className="text-fg-subtle">{name}</dt>
            <dd className="min-w-0 truncate text-fg-muted">{value}</dd>
          </div>
        ))}
      </dl>
      <div className="text-xs text-fg-subtle">{t("tasks.log")}</div>
      {log.length === 0 ? (
        <p className="text-xs text-fg-muted">{t(isActive(task) ? "tasks.noLogYet" : "tasks.noLog")}</p>
      ) : (
        <pre
          ref={box}
          onScroll={(event) => {
            const node = event.currentTarget;
            following.current = node.scrollHeight - node.scrollTop - node.clientHeight < 8;
          }}
          data-selectable
          className="max-h-40 overflow-auto rounded-control bg-surface-2 p-2 font-mono text-[11px] leading-relaxed wrap-anywhere whitespace-pre-wrap text-fg-muted"
        >
          {log.map((line) => (
            <div key={line.seq} className={cn(line.level === "error" && "text-danger", line.level === "warn" && "text-warning")}>
              {lineText(task, line)}
            </div>
          ))}
        </pre>
      )}
    </div>
  );
}

function TasksPanel() {
  const { t } = useTranslation();
  const tasks = useTasks((state) => state.tasks);
  const now = useTicking(tasks.some(isActive));
  return (
    <div className="flex max-h-[60vh] w-96 flex-col">
      <header className="flex items-center justify-between gap-2 border-b border-border px-3 py-2">
        <h2 className="text-[13px] font-semibold text-fg">{t("tasks.title")}</h2>
        <Button size="sm" variant="ghost" disabled={!tasks.some((task) => !isActive(task))} onClick={() => void clearFinished()}>
          {t("tasks.clear")}
        </Button>
      </header>
      {tasks.length === 0 ? (
        <p className="px-3 py-6 text-center text-[13px] text-fg-muted">{t("tasks.none")}</p>
      ) : (
        <ScrollArea className="min-h-0 flex-1">
          <ul>
            {tasks.map((task) => (
              <TaskRow key={task.id} task={task} now={now} />
            ))}
          </ul>
        </ScrollArea>
      )}
    </div>
  );
}

/** The status bar entry: what runs now, and the panel of all tasks. */
export function TasksIndicator() {
  const { t } = useTranslation();
  const tasks = useTasks((state) => state.tasks);
  const { active, lead, progress } = summary(tasks);
  return (
    <Popover content={<TasksPanel />} label={t("tasks.title")} placement="top-end">
      <button
        type="button"
        aria-label={active > 0 ? t("tasks.runningCount", { count: active }) : t("tasks.title")}
        className="flex h-5 min-w-0 cursor-default items-center gap-1.5 rounded-control px-1.5 text-fg-muted outline-none hover:bg-hover focus-visible:ring-2 focus-visible:ring-ring"
      >
        {lead ? (
          <>
            <Spinner className="size-3" />
            <span className="max-w-48 truncate">{title(lead)}</span>
            <Progress value={progress} label={title(lead)} className="w-16" />
            {active > 1 && <span className="tabular-nums">+{active - 1}</span>}
          </>
        ) : (
          <ListChecks size={13} />
        )}
      </button>
    </Popover>
  );
}
