// The steps the agent keeps of its task (its `update_tasks` calls), above the composer.

import { Check, ChevronDown, ChevronRight, Circle, CircleDot } from "lucide-react";
import { useMemo, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { cn } from "@devforge/ui";

import { tasksOf, type TaskItem } from "./agentModel.ts";
import { useAgent } from "./agentStore.ts";

const ICONS: Record<TaskItem["status"], ReactNode> = {
  done: <Check size={12} className="text-success" />,
  active: <CircleDot size={12} className="text-primary" />,
  pending: <Circle size={12} className="text-fg-subtle" />,
};

export function AgentTasks({ busy }: { busy: boolean }) {
  const { t } = useTranslation();
  const steps = useAgent((state) => state.steps);
  const [open, setOpen] = useState(true);
  const tasks = useMemo(() => tasksOf(steps), [steps]);
  const done = tasks.filter((task) => task.status === "done").length;
  if (tasks.length === 0 || (!busy && done === tasks.length)) return null;
  const active = tasks.find((task) => task.status === "active");
  return (
    <section aria-label={t("ai.agent.tasks.title")} className="shrink-0 border-t border-border text-xs">
      <button
        type="button"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
        className="flex w-full items-center gap-1.5 px-2 py-1 text-left text-fg-muted hover:bg-hover focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring"
      >
        {open ? <ChevronDown size={12} /> : <ChevronRight size={12} />}
        <span className="shrink-0">{t("ai.agent.tasks.progress", { done, count: tasks.length })}</span>
        {!open && active ? <span className="min-w-0 truncate text-fg">{active.title}</span> : null}
      </button>
      {open ? (
        <ul className="max-h-40 overflow-auto px-2 pb-1.5">
          {tasks.map((task, i) => (
            <li key={i} className="flex items-start gap-1.5 py-0.5">
              <span role="img" aria-label={t(`ai.agent.tasks.${task.status}`)} className="mt-0.5 shrink-0">
                {ICONS[task.status]}
              </span>
              <span className={cn("min-w-0 break-words", task.status === "done" ? "text-fg-muted" : "text-fg")}>{task.title}</span>
            </li>
          ))}
        </ul>
      ) : null}
    </section>
  );
}
