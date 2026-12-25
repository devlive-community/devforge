// What goes on in the background of the agent's window: the list shown where a new session
// begins, and, for a task that works in a copy of the project, in place of the composer, what can be done with the task whose session is open.

import { Button, ConfirmDialog, Spinner, cn } from "@devforge/ui";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";

import { settled, stateOf, titleOf, type BackgroundChange, type BackgroundTask } from "./backgroundModel.ts";
import { useAgent } from "./agentStore.ts";
import { actOn, changesOf, compare, refreshBackground, useBackground } from "./backgroundStore.ts";

function State({ task }: { task: BackgroundTask }) {
  const { t } = useTranslation();
  const state = stateOf(task, useAgent((store) => store.waiting));
  const going = state === "running" || state === "preparing";
  return (
    <span className="flex shrink-0 items-center gap-1 text-[11px] text-fg-muted">
      {going ? <Spinner className="size-3" /> : null}
      <span className={cn(state === "finished" && "text-success", state === "failed" && "text-danger", state === "waiting" && "text-warning")}>{t(`ai.agent.background.state.${state}`)}</span>
    </span>
  );
}

export function BackgroundList({ onOpen }: { onOpen: (session: number) => void }) {
  const { t } = useTranslation();
  const apart = useBackground((state) => state.tasks);
  const { sessions, running } = useAgent();
  // Those that work in the project itself are listed as long as they do.
  const inside = sessions.filter((session) => running.includes(session.id)).map((session) => ({ id: -session.id, text: session.title, state: "running" as const, session: session.id }));
  const tasks: BackgroundTask[] = [...inside, ...apart];
  if (tasks.length === 0) return null;
  return (
    <section aria-label={t("ai.agent.background.title")} className="flex flex-col gap-1 text-xs">
      <h3 className="px-1 font-medium text-fg-muted">{t("ai.agent.background.title")}</h3>
      <ul className="overflow-hidden rounded-md border border-border">
        {tasks.map((task) => (
          <li key={task.id} className="border-b border-border last:border-b-0">
            <button
              type="button"
              disabled={!task.session}
              title={task.text}
              onClick={() => task.session && onOpen(task.session)}
              className="flex w-full items-center gap-2 px-2 py-1.5 text-left hover:bg-hover focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring"
            >
              <span className="min-w-0 flex-1 truncate text-fg">{titleOf(task)}</span>
              <State task={task} />
            </button>
          </li>
        ))}
      </ul>
    </section>
  );
}

const STATUS_TONES: Record<string, string> = { A: "text-success", M: "text-warning", D: "text-danger" };

export function BackgroundBar({ task, onGone }: { task: BackgroundTask; onGone: () => void }) {
  const { t } = useTranslation();
  const [changes, setChanges] = useState<BackgroundChange[] | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [asking, setAsking] = useState(false);
  const finished = task.state === "finished";

  useEffect(() => {
    if (!finished) return undefined;
    let live = true;
    void changesOf(task.id).then((found) => live && setChanges(found));
    return () => {
      live = false;
    };
  }, [finished, task.id]);

  const act = async (name: string) => {
    setBusy(name);
    try {
      const done = await actOn(task.id, name);
      await refreshBackground();
      if (done !== undefined && name === "discard") onGone();
    } finally {
      setBusy(null);
      setAsking(false);
    }
  };
  const button = (name: string, variant: "primary" | "secondary" | "ghost", onClick: () => void = () => void act(name)) => (
    <Button size="sm" variant={variant} loading={busy === name && !asking} disabled={busy !== null} onClick={onClick}>
      {t(`ai.agent.background.${name}` as never)}
    </Button>
  );

  return (
    <section aria-label={t("ai.agent.background.task")} className="flex shrink-0 flex-col gap-1.5 border-t border-border p-2 text-xs">
      <div className="flex items-center gap-2">
        <span className="min-w-0 flex-1 truncate font-medium text-fg">{t("ai.agent.background.task")}</span>
        <State task={task} />
      </div>
      {task.error ? <p className="break-words text-danger">{task.error}</p> : null}
      {task.state === "committed" && task.branch ? <p className="break-words text-fg-muted">{t("ai.agent.background.onBranch", { branch: task.branch })}</p> : null}
      {finished ? (
        <ul aria-label={t("ai.agent.background.changes")} className="h-28 overflow-auto rounded-md border border-border py-0.5">
          {changes === null ? (
            <li className="flex justify-center p-2">
              <Spinner className="size-3" />
            </li>
          ) : changes.length === 0 ? (
            <li className="px-2 py-1 text-fg-muted">{t("ai.agent.background.noChanges")}</li>
          ) : (
            changes.map((change) => (
              <li key={change.path}>
                <button
                  type="button"
                  title={change.path}
                  onClick={() => void compare(task.id, change.path)}
                  className="flex w-full gap-2 px-2 py-0.5 text-left font-mono text-[11px] text-fg hover:bg-hover focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring"
                >
                  <span className={cn("w-3 shrink-0", STATUS_TONES[change.status] ?? "text-fg-muted")}>{change.status}</span>
                  <span className="min-w-0 truncate">{change.path}</span>
                </button>
              </li>
            ))
          )}
        </ul>
      ) : (
        <p className="text-fg-muted">{t(settled(task) ? "ai.agent.background.settled" : "ai.agent.background.hint")}</p>
      )}
      <div className="flex flex-wrap justify-end gap-1.5">
        {task.state === "running" ? button("stop", "secondary") : null}
        {settled(task) ? button("discard", "ghost") : button("discard", "ghost", () => setAsking(true))}
        {finished && changes?.length ? button("commit", "secondary") : null}
        {finished && changes?.length ? button("apply", "primary") : null}
      </div>
      <ConfirmDialog
        open={asking}
        onOpenChange={(open) => !open && busy === null && setAsking(false)}
        title={t("ai.agent.background.confirmTitle")}
        message={t("ai.agent.background.confirmMessage")}
        confirmLabel={t("ai.agent.background.discard")}
        cancelLabel={t("common.cancel")}
        closeLabel={t("common.close")}
        onConfirm={() => void act("discard")}
        danger
        busy={busy !== null}
      />
    </section>
  );
}
