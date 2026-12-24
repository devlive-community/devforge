import { Button, Empty, IconButton, Input, Spinner, cn, toast } from "@devforge/ui";
import { CircleX, Info, Play, Square, TriangleAlert, type LucideIcon } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";

import { openFile } from "../editor/store.ts";
import { errorText } from "../errors.ts";
import { pluginText } from "../i18n.ts";
import { FileHeading } from "../search/FileHeading.tsx";
import { countLevels, levelOf, narrow, type Level, type Problem } from "./list.ts";
import { inspectProject, stopInspection, useProblems } from "./store.ts";

const LEVELS: { level: Level; Icon: LucideIcon; color: string }[] = [
  { level: "error", Icon: CircleX, color: "text-danger" },
  { level: "warning", Icon: TriangleAlert, color: "text-warning" },
  { level: "info", Icon: Info, color: "text-fg-muted" },
];

const words = (problem: Problem) => problem.message ?? pluginText(problem.plugin ?? "", problem.key ?? "", problem.params);

function go(path: string, { line, from, to }: Problem): void {
  openFile(path, { reveal: { line, from, to } }).catch((reason: unknown) => toast({ title: errorText(reason), tone: "danger" }));
}

/** The problems of the project's code, by file, as the last inspection found them. */
export function ProblemsPanel() {
  const { t, i18n } = useTranslation();
  const { running, done, total, files, summary, failure } = useProblems();
  const [levels, setLevels] = useState<ReadonlySet<Level>>(new Set<Level>(["error", "warning", "info"]));
  const [filter, setFilter] = useState("");
  const [active, setActive] = useState(0);
  const list = useRef<HTMLDivElement>(null);
  const counts = useMemo(() => countLevels(files), [files]);
  const shown = useMemo(() => narrow(files, levels, filter, words), [files, levels, filter, i18n.language]);
  const places = useMemo(() => shown.flatMap((file) => file.problems.map((problem) => ({ path: file.path, problem }))), [shown]);
  const chosen = Math.max(0, Math.min(active, places.length - 1));

  useEffect(() => {
    list.current?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: "nearest" });
  }, [chosen]);

  const onKeyDown = (event: React.KeyboardEvent) => {
    // The buttons of the bar keep their keys.
    if (event.target instanceof HTMLButtonElement) return;
    if (event.key === "ArrowDown") setActive(Math.min(chosen + 1, places.length - 1));
    else if (event.key === "ArrowUp") setActive(Math.max(chosen - 1, 0));
    else if (event.key === "Enter" && !event.nativeEvent.isComposing) {
      const place = places[chosen];
      if (place) go(place.path, place.problem);
    } else return;
    event.preventDefault();
  };

  const toggle = (level: Level) => {
    const next = new Set(levels);
    if (!next.delete(level)) next.add(level);
    setLevels(next);
  };

  let status = "";
  if (failure) status = failure;
  else if (running) status = t("problems.running", { done, total });
  else if (summary?.failed.length) status = t("problems.failed", { plugins: summary.failed.join(", ") });
  else if (summary?.limited) status = t("problems.limited");
  else if (summary) status = t("problems.summary", { problems: summary.problems, files: summary.files });

  let empty: string | null = null;
  if (places.length === 0 && !running) {
    if (failure) empty = failure;
    else if (files.length > 0) empty = t("problems.noMatch");
    else empty = t(summary ? "problems.nothing" : "problems.notYet");
  }

  let index = 0;
  return (
    <div className="flex min-h-0 flex-1 flex-col" onKeyDown={onKeyDown}>
      <div className="flex shrink-0 items-center gap-2 px-3 pb-2">
        {running ? (
          <IconButton size="sm" label={t("problems.stop")} icon={<Square size={14} />} onClick={stopInspection} />
        ) : (
          <IconButton size="sm" label={t("problems.inspect")} icon={<Play size={14} />} onClick={() => void inspectProject()} />
        )}
        {LEVELS.map(({ level, Icon, color }) => (
          <Button key={level} size="sm" variant={levels.has(level) ? "secondary" : "ghost"} aria-pressed={levels.has(level)} aria-label={t(`problems.levels.${level}`, { count: counts[level] })} onClick={() => toggle(level)}>
            <Icon size={13} className={color} />
            <span className="tabular-nums">{counts[level]}</span>
          </Button>
        ))}
        <div className="w-64">
          <Input size="sm" aria-label={t("problems.filter")} placeholder={t("problems.filter")} value={filter} onValueChange={setFilter} />
        </div>
        {running && <Spinner />}
        <span role="status" className={cn("min-w-0 truncate text-[12px]", failure ? "text-danger" : summary?.failed.length ? "text-warning" : "text-fg-muted")}>
          {status}
        </span>
      </div>
      {empty !== null ? (
        <div className="flex min-h-0 flex-1 items-center justify-center border-t border-border">
          <Empty icon={<TriangleAlert size={24} strokeWidth={1.5} />} title={empty} />
        </div>
      ) : (
        <div ref={list} role="listbox" tabIndex={0} aria-label={t("problems.list")} className="min-h-0 flex-1 overflow-auto border-t border-border p-1 outline-none">
          {shown.map((file) => (
            <div key={file.path} role="group" aria-label={file.relative}>
              <FileHeading path={file.path} relative={file.relative} count={file.problems.length} />
              {file.problems.map((problem, i) => {
                const at = index++;
                const { Icon, color } = LEVELS.find(({ level }) => level === levelOf(problem.severity)) ?? LEVELS[0]!;
                return (
                  <div
                    key={i}
                    role="option"
                    aria-selected={at === chosen}
                    onClick={() => {
                      setActive(at);
                      go(file.path, problem);
                    }}
                    className={cn("flex h-6 cursor-default items-center gap-2 rounded-control pr-2 pl-7 text-[12px]", at === chosen ? "bg-primary-soft" : "hover:bg-hover")}
                  >
                    <Icon size={13} className={cn("shrink-0", color)} />
                    <span className="min-w-0 truncate text-fg">{words(problem)}</span>
                    <span className="shrink-0 font-mono text-fg-subtle tabular-nums">:{problem.line + 1}</span>
                  </div>
                );
              })}
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
