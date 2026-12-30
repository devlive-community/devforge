// The platform's debug tool window: the program's frames and variables while it is stopped,
// the stepping commands, and every breakpoint of the project.

import { Checkbox, Empty, IconButton, Input, Select, Spinner, cn } from "@devforge/ui";
import { ArrowDownToLine, ArrowUpFromLine, Bug, ChevronRight, Eye, Pause, Play, Redo2, RefreshCw, Square, TriangleAlert, X } from "lucide-react";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";

import { openFile } from "../editor/store.ts";
import { pluginText } from "../i18n.ts";
import { stop } from "../run/store.ts";
import {
  type Breakpoint,
  type Session,
  type Variable,
  command,
  evaluate,
  reloadClasses,
  selectFrame,
  selectSession,
  selectThread,
  stopAtExceptions,
  toggleNode,
  unwatchField,
  updateBreakpoint,
  useDebug,
  watchField,
} from "./store.ts";

type View = "variables" | "breakpoints";

function fileName(path: string): string {
  return path.split(/[\\/]/).at(-1) ?? path;
}

function Toolbar({ session }: { session: Session | undefined }) {
  const { t } = useTranslation();
  const stopped = session?.state === "stopped";
  const running = session?.state === "running";
  const reloading = useDebug((state) => state.reloading !== null);
  return (
    <div className="flex w-9 shrink-0 flex-col items-center gap-1 border-r border-border py-1.5">
      <IconButton size="sm" label={t("action.resume")} icon={<Play size={14} className="text-success" />} disabled={!stopped} onClick={() => void command("resume")} />
      <IconButton size="sm" label={t("action.pause")} icon={<Pause size={14} />} disabled={!running} onClick={() => void command("pause")} />
      <IconButton size="sm" label={t("action.stepOver")} icon={<Redo2 size={14} />} disabled={!stopped} onClick={() => void command("stepOver")} />
      <IconButton size="sm" label={t("action.stepInto")} icon={<ArrowDownToLine size={14} />} disabled={!stopped} onClick={() => void command("stepInto")} />
      <IconButton size="sm" label={t("action.stepOut")} icon={<ArrowUpFromLine size={14} />} disabled={!stopped} onClick={() => void command("stepOut")} />
      {session?.canReload && (
        <IconButton
          size="sm"
          label={t("action.reloadClasses")}
          icon={reloading ? <Spinner className="size-3.5" /> : <RefreshCw size={14} />}
          disabled={reloading || !(stopped || running)}
          onClick={() => void reloadClasses()}
        />
      )}
      <IconButton
        size="sm"
        label={t("action.stop")}
        icon={<Square size={13} />}
        disabled={!session}
        onClick={() => session && void stop(session.id)}
      />
    </div>
  );
}

function Frames() {
  const { t } = useTranslation();
  const threads = useDebug((state) => state.threads);
  const thread = useDebug((state) => state.thread);
  const frames = useDebug((state) => state.frames);
  const frame = useDebug((state) => state.frame);
  return (
    <div className="flex min-h-0 w-2/5 min-w-40 shrink-0 flex-col border-r border-border">
      {threads.length > 1 && (
        <div className="shrink-0 border-b border-border p-1.5">
          <Select
            size="sm"
            aria-label={t("debug.panel.thread")}
            value={thread === null ? null : String(thread)}
            onValueChange={(value: string) => void selectThread(Number(value))}
            options={threads.map((th) => ({ value: String(th.id), label: th.name }))}
            className="w-full"
          />
        </div>
      )}
      <ul aria-label={t("debug.panel.frames")} className="min-h-0 flex-1 overflow-auto py-1 text-xs">
        {frames.map((f) => (
          <li key={f.id}>
            <button
              type="button"
              onClick={() => void selectFrame(f.id)}
              className={cn(
                "flex w-full cursor-default items-baseline gap-1.5 px-2.5 py-0.5 text-left outline-none focus-visible:bg-hover",
                f.id === frame ? "bg-primary-soft text-fg" : "hover:bg-hover",
                f.hint === "subtle" && f.id !== frame && "text-fg-subtle",
              )}
            >
              <span className="truncate font-mono">{f.name}</span>
              <span className="shrink-0 truncate text-fg-muted">
                {f.path ? `${f.source ?? fileName(f.path)}:${f.line}` : (f.source ?? "")}
              </span>
            </button>
          </li>
        ))}
      </ul>
    </div>
  );
}

/** `parent` is the object `variable` is a field of. */
function VariableRow({ variable, path, depth, parent }: { variable: Variable; path: string; depth: number; parent?: number | undefined }) {
  const { t } = useTranslation();
  const watchable = useDebug((state) => state.sessions.find((s) => s.id === state.current)?.canWatch ?? false);
  const open = useDebug((state) => state.open[path] ?? false);
  const expandable = variable.reference > 0;
  return (
    <li>
      <div className="group flex items-center pr-2 hover:bg-hover">
      <button
        type="button"
        onClick={() => expandable && void toggleNode(path, variable.reference)}
        style={{ paddingLeft: 8 + depth * 14 }}
        className="flex min-w-0 flex-1 cursor-default items-center gap-1 py-0.5 text-left outline-none focus-visible:bg-hover"
      >
        <ChevronRight size={12} className={cn("shrink-0 text-fg-subtle transition-transform", !expandable && "invisible", open && "rotate-90")} />
        <span className="shrink-0 font-mono text-(--df-syntax-property)">{variable.name}</span>
        <span className="shrink-0 text-fg-subtle">=</span>
        <span className="min-w-0 truncate font-mono text-fg">{variable.value}</span>
        {variable.type && <span className="shrink-0 truncate text-fg-subtle">{variable.type}</span>}
      </button>
      {watchable && parent !== undefined && (
        <IconButton
          size="sm"
          label={t("debug.watches.add", { field: variable.name })}
          icon={<Eye size={13} />}
          onClick={() => void watchField(parent, variable.name, "write")}
          className="-my-1 opacity-0 group-hover:opacity-100 focus-visible:opacity-100"
        />
      )}
      </div>
      {open && expandable && <Children reference={variable.reference} path={path} depth={depth + 1} />}
    </li>
  );
}

function Children({ reference, path, depth }: { reference: number; path: string; depth: number }) {
  const { t } = useTranslation();
  const children = useDebug((state) => state.children[reference]);
  const pad = { paddingLeft: 8 + depth * 14 + 16 };
  if (!children || children.state === "loading") {
    return (
      <div style={pad} className="flex items-center gap-1.5 py-0.5 text-fg-subtle">
        <Spinner className="size-3" />
        {t("debug.panel.loading")}
      </div>
    );
  }
  if (children.state === "failed") {
    return (
      <div style={pad} className="py-0.5 text-danger">
        {children.error}
      </div>
    );
  }
  if (children.variables.length === 0) {
    return (
      <div style={pad} className="py-0.5 text-fg-subtle">
        {t("debug.panel.noVariables")}
      </div>
    );
  }
  return (
    <ul>
      {children.variables.map((variable, index) => (
        <VariableRow key={`${variable.name}#${index}`} variable={variable} path={`${path}/${variable.name}#${index}`} depth={depth} parent={depth > 1 ? reference : undefined} />
      ))}
    </ul>
  );
}

function Variables() {
  const { t } = useTranslation();
  const scopes = useDebug((state) => state.scopes);
  const open = useDebug((state) => state.open);
  const evaluation = useDebug((state) => state.evaluation);
  const [expression, setExpression] = useState("");
  return (
    <div className="flex min-h-0 min-w-0 flex-1 flex-col">
      <div className="shrink-0 border-b border-border p-1.5">
        <Input
          size="sm"
          value={expression}
          onValueChange={setExpression}
          placeholder={t("debug.panel.evaluate")}
          aria-label={t("debug.panel.evaluate")}
          className="w-full font-mono"
          onKeyDown={(event) => {
            if (event.key === "Enter") void evaluate(expression);
          }}
        />
      </div>
      <ul aria-label={t("debug.panel.variables")} className="min-h-0 flex-1 overflow-auto py-1 text-xs">
        {evaluation && (
          <li className="border-b border-border pb-1">
            {evaluation.result ? (
              <ul>
                <VariableRow variable={evaluation.result} path={`=${evaluation.expression}`} depth={0} />
              </ul>
            ) : (
              <div className={cn("px-2.5 py-0.5 font-mono", evaluation.error ? "text-danger" : "text-fg-subtle")}>
                {evaluation.error ?? (
                  <span className="inline-flex items-center gap-1.5">
                    <Spinner className="size-3" />
                    {t("debug.panel.loading")}
                  </span>
                )}
              </div>
            )}
          </li>
        )}
        {scopes.map((scope) => (
          <li key={scope.name}>
            <button
              type="button"
              onClick={() => void toggleNode(scope.name, scope.reference)}
              className="flex w-full cursor-default items-center gap-1 px-2 py-0.5 text-left font-medium text-fg-muted outline-none hover:bg-hover focus-visible:bg-hover"
            >
              <ChevronRight size={12} className={cn("shrink-0 transition-transform", open[scope.name] && "rotate-90")} />
              {scope.name}
            </button>
            {open[scope.name] && <Children reference={scope.reference} path={scope.name} depth={1} />}
          </li>
        ))}
      </ul>
    </div>
  );
}

/** A text of a breakpoint (its condition or log message) changed when the field is left. */
function BreakpointField({ value, label, onCommit }: { value: string; label: string; onCommit(value: string): void }) {
  const [text, setText] = useState(value);
  useEffect(() => setText(value), [value]);
  const commit = () => text !== value && onCommit(text);
  return (
    <Input
      size="sm"
      value={text}
      onValueChange={setText}
      placeholder={label}
      aria-label={label}
      className="w-36 font-mono"
      onBlur={commit}
      onKeyDown={(event) => {
        if (event.key === "Enter") commit();
      }}
    />
  );
}

function BreakpointRow({ path, breakpoint }: { path: string; breakpoint: Breakpoint }) {
  const { t } = useTranslation();
  const where = `${fileName(path)}:${breakpoint.line}`;
  return (
    <li className="flex items-center gap-2 px-2.5 py-1 hover:bg-hover">
      <Checkbox
        checked={breakpoint.enabled}
        onCheckedChange={(enabled) => updateBreakpoint(path, breakpoint.line, { enabled })}
        label={<span className="sr-only">{t("debug.breakpoints.enabled", { where })}</span>}
      />
      <button
        type="button"
        title={path}
        onClick={() => void openFile(path, { reveal: { line: breakpoint.line - 1, from: 0, to: 0 } })}
        className="min-w-0 flex-1 cursor-default truncate text-left font-mono outline-none hover:underline focus-visible:underline"
      >
        {where}
        {breakpoint.verified === false && (
          <span className="ml-2 font-sans text-fg-subtle">{breakpoint.message ?? t("debug.breakpoints.unverified")}</span>
        )}
      </button>
      <BreakpointField
        value={breakpoint.condition ?? ""}
        label={t("debug.breakpoints.condition")}
        onCommit={(condition) => updateBreakpoint(path, breakpoint.line, { condition: condition || null })}
      />
      <BreakpointField
        value={breakpoint.logMessage ?? ""}
        label={t("debug.breakpoints.log")}
        onCommit={(logMessage) => updateBreakpoint(path, breakpoint.line, { logMessage: logMessage || null })}
      />
      <IconButton size="sm" label={t("debug.breakpoints.remove", { where })} icon={<X size={13} />} onClick={() => updateBreakpoint(path, breakpoint.line, null)} />
    </li>
  );
}

/** Which exceptions stop a program, by the debuggers that can. */
function Exceptions() {
  const { t } = useTranslation();
  const exceptions = useDebug((state) => state.exceptions);
  if (exceptions.length === 0) return null;
  return (
    <div role="group" aria-label={t("debug.exceptions.title")} className="flex shrink-0 flex-wrap items-center gap-x-4 gap-y-1 border-b border-border px-2.5 py-1.5 text-xs">
      <span className="text-fg-muted">{t("debug.exceptions.title")}</span>
      {exceptions.flatMap(({ type, plugin, filters }) =>
        filters.map((filter) => (
          <Checkbox
            key={`${type}/${filter.id}`}
            checked={filter.enabled}
            onCheckedChange={(enabled) => void stopAtExceptions(type, filter.id, enabled)}
            label={pluginText(plugin, filter.title)}
          />
        )),
      )}
    </div>
  );
}

/** The fields the program shown stops at. */
function Watches() {
  const { t } = useTranslation();
  const session = useDebug((state) => state.current);
  const watches = useDebug((state) => (session === null ? undefined : state.watches[session]));
  if (!watches || watches.length === 0) return null;
  return (
    <ul aria-label={t("debug.watches.title")} className="shrink-0 border-b border-border py-1 text-xs">
      {watches.map((watch) => (
        <li key={watch.id} className="flex items-center gap-2 px-2.5 py-1 hover:bg-hover">
          <Eye size={13} className="shrink-0 text-fg-muted" />
          <span className="min-w-0 flex-1 truncate font-mono">
            {watch.description}
            {!watch.verified && <span className="ml-2 font-sans text-fg-subtle">{t("debug.breakpoints.unverified")}</span>}
          </span>
          <IconButton size="sm" label={t("debug.watches.remove", { field: watch.description })} icon={<X size={13} />} onClick={() => void unwatchField(watch.id)} />
        </li>
      ))}
    </ul>
  );
}

function Breakpoints() {
  const { t } = useTranslation();
  const files = useDebug((state) => state.breakpoints);
  const listed = Object.entries(files).filter(([, list]) => list.length > 0);
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <Exceptions />
      <Watches />
      {listed.length === 0 ? (
        <div className="flex min-h-0 flex-1 items-center justify-center">
          <Empty title={t("debug.breakpoints.empty")} />
        </div>
      ) : (
        <ul aria-label={t("debug.panel.breakpoints")} className="min-h-0 flex-1 overflow-auto py-1 text-xs">
          {listed.flatMap(([path, list]) => list.map((breakpoint) => <BreakpointRow key={`${path}:${breakpoint.line}`} path={path} breakpoint={breakpoint} />))}
        </ul>
      )}
    </div>
  );
}

/** The exception the program stopped at. */
function ExceptionBar() {
  const { t } = useTranslation();
  const exception = useDebug((state) => state.exception);
  if (!exception) return null;
  return (
    <div role="status" title={exception.stack} className="flex shrink-0 items-center gap-1.5 border-b border-border bg-danger-soft px-2.5 py-1 text-xs text-fg">
      <TriangleAlert size={13} className="shrink-0 text-danger" aria-label={t("debug.panel.exception")} />
      <span className="shrink-0 font-mono">{exception.id}</span>
      {exception.description && <span className="truncate text-fg-muted">{exception.description}</span>}
    </div>
  );
}

function StateText({ session }: { session: Session | undefined }) {
  const { t } = useTranslation();
  if (!session) return <Empty icon={<Bug size={24} strokeWidth={1.5} />} title={t("debug.panel.empty")} />;
  const text = session.state === "starting" ? t("debug.panel.starting") : t("debug.panel.running");
  return <Empty icon={session.state === "starting" ? <Spinner className="size-6" /> : undefined} title={text} />;
}

/** The platform's debug tool window. */
export function DebugPanel() {
  const { t } = useTranslation();
  const sessions = useDebug((state) => state.sessions);
  const current = useDebug((state) => state.current);
  const frames = useDebug((state) => state.frames);
  const [view, setView] = useState<View>("variables");
  const session = sessions.find((s) => s.id === current);
  return (
    <div className="flex min-h-0 flex-1">
      <Toolbar session={session} />
      <div className="flex min-h-0 min-w-0 flex-1 flex-col">
        <div className="flex h-8 shrink-0 items-end gap-2 border-b border-border px-2">
          <div role="tablist" aria-label={t("debug.panel.views")} className="flex flex-1 items-end gap-0.5">
            {(["variables", "breakpoints"] as const).map((value) => (
              <button
                key={value}
                type="button"
                role="tab"
                aria-selected={view === value}
                onClick={() => setView(value)}
                className={cn(
                  "-mb-px h-7 cursor-default border-b-2 px-2 text-xs outline-none focus-visible:ring-2 focus-visible:ring-ring",
                  view === value ? "border-primary text-fg" : "border-transparent text-fg-muted hover:text-fg",
                )}
              >
                {value === "variables" ? t("debug.panel.frames") : t("debug.panel.breakpoints")}
              </button>
            ))}
          </div>
          {sessions.length > 1 && (
            <Select
              size="sm"
              aria-label={t("debug.panel.session")}
              value={current === null ? null : String(current)}
              onValueChange={(value: string) => selectSession(Number(value))}
              options={sessions.map((s) => ({ value: String(s.id), label: s.name }))}
              className="mb-1 w-40"
            />
          )}
        </div>
        {view === "breakpoints" ? (
          <Breakpoints />
        ) : session?.state === "stopped" && frames.length > 0 ? (
          <>
            <ExceptionBar />
            <div className="flex min-h-0 flex-1">
              <Frames />
              <Variables />
            </div>
          </>
        ) : (
          <div className="flex min-h-0 flex-1 items-center justify-center">
            <StateText session={session} />
          </div>
        )}
      </div>
    </div>
  );
}
