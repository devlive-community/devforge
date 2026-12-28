// The run console: a tab for each execution of the window, its output with ANSI colors, how
// it ended, and a line to type into its input.

import { Empty, IconButton, Input, Spinner, cn } from "@devforge/ui";
import { Globe, Layers, Play, Square, X } from "lucide-react";
import type { TFunction } from "i18next";
import { memo, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";

import { pluginErrorMessage } from "../errors.ts";
import { ConsoleText } from "./ConsoleText.tsx";
import { openUrl, useLinks } from "./linkStore.ts";
import { isActive, modeOf, type Block, type Execution } from "./model.ts";
import { CoverageList } from "./CoverageList.tsx";
import { useCoverage } from "./coverageStore.ts";
import { ProblemList } from "./ProblemList.tsx";
import { problemsOf } from "./problems.ts";
import { build, closeExecution, run, sendInput, show, showThreads, stop, useRun } from "./store.ts";
import { TestDetails, TestTree } from "./TestPanel.tsx";

/** The plugin of a run configuration type (`<plugin>/<id>`), whose messages word its errors. */
function pluginOf(type: string): string {
  const at = type.lastIndexOf("/");
  return at < 0 ? type : type.slice(0, at);
}

/** What the user calls `execution`: its configuration's name, or what is done to the project. */
function titleOf(t: TFunction, execution: Execution): string {
  switch (execution.build) {
    case "build":
      return t("run.build.build");
    case "rebuild":
      return t("run.build.rebuild");
    case "clean":
      return t("run.build.clean");
    case "check":
      return t("run.build.check");
    case "module":
      return t("run.build.module");
    default:
      return execution.name;
  }
}

function StateDot({ execution }: { execution: Execution }) {
  if (isActive(execution)) return <span className="size-1.5 shrink-0 rounded-full bg-success" />;
  const failed = execution.state === "failed" || (execution.exitCode !== null && execution.exitCode !== 0 && !execution.stopped);
  return <span className={cn("size-1.5 shrink-0 rounded-full", failed ? "bg-danger" : "bg-fg-subtle")} />;
}

/** How the execution ended, as the last line of its output. */
function Ending({ execution }: { execution: Execution }) {
  const { t } = useTranslation();
  if (execution.note) return null;
  if (execution.state === "starting") {
    return (
      <div className="flex items-center gap-2 py-1 text-fg-muted">
        <Spinner /> {execution.waiting ? t("run.console.waiting", { name: execution.waiting }) : t("run.console.starting")}
      </div>
    );
  }
  if (execution.state === "running") return null;
  if (execution.build && execution.error) {
    return <div className="py-1 text-danger">{pluginErrorMessage(pluginOf(execution.type), execution.error)}</div>;
  }
  if (execution.build && execution.exitCode === 0) return <div className="py-1 text-success">{t("run.build.done")}</div>;
  if (execution.state === "failed") {
    return (
      <div className="py-1 text-danger">
        {t("run.console.failed")}
        {execution.error ? `: ${pluginErrorMessage(pluginOf(execution.type), execution.error)}` : ""}
      </div>
    );
  }
  const text =
    execution.exitCode !== null
      ? t("run.console.exited", { code: execution.exitCode })
      : execution.signal !== null
        ? t("run.console.signal", { signal: execution.signal })
        : t("run.console.stopped");
  return <div className="py-1 text-fg-muted">{text}</div>;
}

/** One block of output; drawn again only when it changed (new output reaches the last ones). */
const BlockView = memo(function BlockView({ block }: { block: Block }) {
  return (
    <span
      className={cn(
        block.stream === "stderr" && "text-danger",
        block.stream === "command" && "text-fg-muted",
        block.stream === "console" && "text-info",
      )}
    >
      <ConsoleText pieces={block.pieces} />
    </span>
  );
});

function Output({ execution }: { execution: Execution }) {
  const { t } = useTranslation();
  const output = useRun((state) => state.outputs[execution.id]);
  const box = useRef<HTMLDivElement>(null);
  /** Whether the view follows new output: it does until the user scrolls up. A note is read from its start. */
  const follow = useRef(!execution.note);

  useLayoutEffect(() => {
    const element = box.current;
    if (element && follow.current) element.scrollTop = element.scrollHeight;
  });

  return (
    <div
      ref={box}
      onScroll={(event) => {
        const element = event.currentTarget;
        follow.current = element.scrollHeight - element.scrollTop - element.clientHeight < 24;
      }}
      className="min-h-0 flex-1 overflow-auto px-3 py-2 font-mono text-xs leading-5 select-text"
    >
      {output?.trimmed && <div className="pb-1 text-fg-subtle">{t("run.console.trimmed")}</div>}
      <pre className="font-mono break-all whitespace-pre-wrap">
        {output?.blocks.map((block) => <BlockView key={block.id} block={block} />)}
      </pre>
      <Ending execution={execution} />
    </div>
  );
}

function InputLine({ execution }: { execution: Execution }) {
  const { t } = useTranslation();
  const [text, setText] = useState("");
  useEffect(() => setText(""), [execution.id]);
  if (execution.state !== "running") return null;
  return (
    <div className="shrink-0 border-t border-border px-2 py-1.5">
      <Input
        size="sm"
        value={text}
        onValueChange={setText}
        placeholder={t("run.console.input")}
        aria-label={t("run.console.input")}
        className="w-full font-mono"
        onKeyDown={(event) => {
          if (event.key === "Enter") {
            void sendInput(execution.id, `${text}\n`);
            setText("");
          }
        }}
      />
    </div>
  );
}

/** What the compiler complained about, beside the console of a run that shows no tests there. */
function Problems({ execution }: { execution: Execution }) {
  const blocks = useRun((state) => state.outputs[execution.id]?.blocks);
  const tested = useRun((state) => (state.tests[execution.id]?.length ?? 0) > 0);
  const find = useLinks((state) => state.find);
  const problems = useMemo(() => (blocks ? problemsOf(blocks, find) : []), [blocks, find]);
  return tested || problems.length === 0 ? null : <ProblemList problems={problems} />;
}

/** Which lines the shown run went through, once that is known. */
function Covered({ execution }: { execution: Execution }) {
  const report = useCoverage((state) => state.report);
  return report?.execution === execution.id ? <CoverageList report={report} /> : null;
}

const TAB =
  "group flex h-7 shrink-0 cursor-default items-center gap-1.5 rounded-t-control border-b-2 px-2 text-xs outline-none focus-visible:ring-2 focus-visible:ring-ring";

/** The platform's run tool window. */
export function RunConsole() {
  const { t } = useTranslation();
  const executions = useRun((state) => state.executions);
  const shown = useRun((state) => state.shown);
  const current = executions.find((e) => e.id === shown) ?? executions[executions.length - 1];
  // The chosen test, per execution.
  const [chosen, setChosen] = useState<Record<number, string>>({});
  // The coverage of a run before the project was opened has a tab of its own.
  const report = useCoverage((state) => state.report);
  const past = report !== null && report.execution === null ? report : null;
  const [pastChosen, setPastChosen] = useState(false);
  const showsPast = past !== null && (pastChosen || !current);
  useEffect(() => setPastChosen(false), [shown]);

  if (!current && !past) {
    return (
      <div className="flex min-h-0 flex-1 items-center justify-center">
        <Empty icon={<Play size={24} strokeWidth={1.5} />} title={t("run.console.empty")} />
      </div>
    );
  }
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div role="tablist" className="flex h-8 shrink-0 items-end gap-0.5 overflow-x-auto border-b border-border px-2">
        {past && (
          <button
            type="button"
            role="tab"
            aria-selected={showsPast}
            onClick={() => setPastChosen(true)}
            className={cn(TAB, showsPast ? "border-primary text-fg" : "border-transparent text-fg-muted hover:text-fg")}
          >
            <span className="max-w-48 truncate">{t("run.coverage.past", { name: past.name })}</span>
          </button>
        )}
        {executions.map((execution) => (
          <div
            key={execution.id}
            role="tab"
            aria-selected={!showsPast && execution.id === current?.id}
            tabIndex={0}
            onClick={() => {
              setPastChosen(false);
              show(execution.id);
            }}
            onKeyDown={(event) => {
              if (event.key !== "Enter" && event.key !== " ") return;
              setPastChosen(false);
              show(execution.id);
            }}
            className={cn(
              TAB,
              !showsPast && execution.id === current?.id ? "border-primary text-fg" : "border-transparent text-fg-muted hover:text-fg",
            )}
          >
            <StateDot execution={execution} />
            <span className="max-w-48 truncate">{titleOf(t, execution)}</span>
            <button
              type="button"
              aria-label={t("run.console.close")}
              onClick={(event) => {
                event.stopPropagation();
                void closeExecution(execution.id);
              }}
              className="ml-0.5 inline-flex size-4 cursor-default items-center justify-center rounded-sm text-fg-subtle opacity-0 outline-none group-hover:opacity-100 hover:text-fg focus-visible:opacity-100"
            >
              <X size={12} />
            </button>
          </div>
        ))}
      </div>
      {showsPast && (
        <div className="flex min-h-0 flex-1">
          <CoverageList report={past} />
        </div>
      )}
      {!showsPast && current && (
      <div className="flex min-h-0 flex-1">
        {!current.note && <div className="flex w-9 shrink-0 flex-col items-center gap-1 border-r border-border py-1.5">
          <IconButton size="sm" label={t("run.console.rerun")} icon={<Play size={14} />} onClick={() => void (current.build ? build(current.build) : run(current.name, modeOf(current)))} />
          <IconButton
            size="sm"
            label={t("run.console.stop")}
            icon={<Square size={13} />}
            disabled={!isActive(current)}
            onClick={() => void stop(current.id)}
          />
          {current.threads && (
            <IconButton size="sm" label={t("run.threads.show")} icon={<Layers size={14} />} disabled={current.state !== "running"} onClick={() => void showThreads(current)} />
          )}
          {current.state === "running" &&
            current.addresses?.map((address) => (
              <IconButton key={address} size="sm" label={t("run.console.open", { address })} icon={<Globe size={14} />} onClick={() => openUrl(address)} />
            ))}
        </div>}
        {current.tests && (
          <TestTree
            key={current.id}
            execution={current}
            selected={chosen[current.id] ?? null}
            onSelect={(id) => setChosen((all) => ({ ...all, [current.id]: id }))}
          />
        )}
        <Problems key={`problems-${current.id}`} execution={current} />
        <Covered execution={current} />
        <div className="flex min-h-0 min-w-0 flex-1 flex-col">
          {current.tests && <TestDetails execution={current} selected={chosen[current.id] ?? null} />}
          <Output key={current.id} execution={current} />
          <InputLine execution={current} />
        </div>
      </div>
      )}
    </div>
  );
}
