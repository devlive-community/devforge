// The run console: a tab for each execution of the window, its output with ANSI colors, how
// it ended, and a line to type into its input.

import { Empty, IconButton, Input, Spinner, cn } from "@devforge/ui";
import { Play, Square, X } from "lucide-react";
import { memo, useEffect, useLayoutEffect, useRef, useState, type CSSProperties } from "react";
import { useTranslation } from "react-i18next";

import { pluginErrorMessage } from "../errors.ts";
import type { Style } from "./ansi.ts";
import { isActive, type Block, type Execution } from "./model.ts";
import { closeExecution, run, sendInput, show, stop, useRun } from "./store.ts";
import { TestDetails, TestTree } from "./TestPanel.tsx";

const ANSI_NAMES = ["black", "red", "green", "yellow", "blue", "magenta", "cyan", "white"];

function ansiColor(color: number | string): string {
  if (typeof color === "string") return color;
  const name = ANSI_NAMES[color % 8] ?? "white";
  return `var(--df-ansi-${color >= 8 ? "bright-" : ""}${name})`;
}

function css(style: Style): CSSProperties | undefined {
  if (style.fg === null && style.bg === null && !style.bold && !style.dim && !style.italic && !style.underline && !style.inverse) {
    return undefined;
  }
  let fg = style.fg === null ? null : ansiColor(style.fg);
  let bg = style.bg === null ? null : ansiColor(style.bg);
  if (style.inverse) [fg, bg] = [bg ?? "var(--df-bg)", fg ?? "var(--df-fg)"];
  return {
    ...(fg ? { color: fg } : {}),
    ...(bg ? { backgroundColor: bg } : {}),
    ...(style.bold ? { fontWeight: 600 } : {}),
    ...(style.dim ? { opacity: 0.7 } : {}),
    ...(style.italic ? { fontStyle: "italic" } : {}),
    ...(style.underline ? { textDecoration: "underline" } : {}),
  };
}

/** The plugin of a run configuration type (`<plugin>/<id>`), whose messages word its errors. */
function pluginOf(type: string): string {
  const at = type.lastIndexOf("/");
  return at < 0 ? type : type.slice(0, at);
}

function StateDot({ execution }: { execution: Execution }) {
  if (isActive(execution)) return <span className="size-1.5 shrink-0 rounded-full bg-success" />;
  const failed = execution.state === "failed" || (execution.exitCode !== null && execution.exitCode !== 0 && !execution.stopped);
  return <span className={cn("size-1.5 shrink-0 rounded-full", failed ? "bg-danger" : "bg-fg-subtle")} />;
}

/** How the execution ended, as the last line of its output. */
function Ending({ execution }: { execution: Execution }) {
  const { t } = useTranslation();
  if (execution.state === "starting") {
    return (
      <div className="flex items-center gap-2 py-1 text-fg-muted">
        <Spinner /> {t("run.console.starting")}
      </div>
    );
  }
  if (execution.state === "running") return null;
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
      {block.pieces.map((piece, p) => (
        <span key={p} style={css(piece.style)}>
          {piece.text}
        </span>
      ))}
    </span>
  );
});

function Output({ execution }: { execution: Execution }) {
  const { t } = useTranslation();
  const output = useRun((state) => state.outputs[execution.id]);
  const box = useRef<HTMLDivElement>(null);
  /** Whether the view follows new output: it does until the user scrolls up. */
  const follow = useRef(true);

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

/** The platform's run tool window. */
export function RunConsole() {
  const { t } = useTranslation();
  const executions = useRun((state) => state.executions);
  const shown = useRun((state) => state.shown);
  const current = executions.find((e) => e.id === shown) ?? executions[executions.length - 1];
  // The chosen test, per execution.
  const [chosen, setChosen] = useState<Record<number, string>>({});

  if (!current) {
    return (
      <div className="flex min-h-0 flex-1 items-center justify-center">
        <Empty icon={<Play size={24} strokeWidth={1.5} />} title={t("run.console.empty")} />
      </div>
    );
  }
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div role="tablist" className="flex h-8 shrink-0 items-end gap-0.5 overflow-x-auto border-b border-border px-2">
        {executions.map((execution) => (
          <div
            key={execution.id}
            role="tab"
            aria-selected={execution.id === current.id}
            tabIndex={0}
            onClick={() => show(execution.id)}
            onKeyDown={(event) => {
              if (event.key === "Enter" || event.key === " ") show(execution.id);
            }}
            className={cn(
              "group flex h-7 shrink-0 cursor-default items-center gap-1.5 rounded-t-control border-b-2 px-2 text-xs outline-none focus-visible:ring-2 focus-visible:ring-ring",
              execution.id === current.id ? "border-primary text-fg" : "border-transparent text-fg-muted hover:text-fg",
            )}
          >
            <StateDot execution={execution} />
            <span className="max-w-48 truncate">{execution.name}</span>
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
      <div className="flex min-h-0 flex-1">
        <div className="flex w-9 shrink-0 flex-col items-center gap-1 border-r border-border py-1.5">
          <IconButton size="sm" label={t("run.console.rerun")} icon={<Play size={14} />} onClick={() => void run(current.name, current.debug ?? false)} />
          <IconButton
            size="sm"
            label={t("run.console.stop")}
            icon={<Square size={13} />}
            disabled={!isActive(current)}
            onClick={() => void stop(current.id)}
          />
        </div>
        {current.tests && (
          <TestTree
            key={current.id}
            execution={current}
            selected={chosen[current.id] ?? null}
            onSelect={(id) => setChosen((all) => ({ ...all, [current.id]: id }))}
          />
        )}
        <div className="flex min-h-0 min-w-0 flex-1 flex-col">
          {current.tests && <TestDetails execution={current} selected={chosen[current.id] ?? null} />}
          <Output key={current.id} execution={current} />
          <InputLine execution={current} />
        </div>
      </div>
    </div>
  );
}
