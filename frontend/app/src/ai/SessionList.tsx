// The session shown, and the others to choose from, found by what was said in them.

import { Input, Popover, cn } from "@devforge/ui";
import { ChevronDown } from "lucide-react";
import { useEffect, useState, type KeyboardEvent } from "react";
import { useTranslation } from "react-i18next";

import { titleOf } from "./backgroundModel.ts";
import { useBackground } from "./backgroundStore.ts";
import { openSession, searchSessions, useAgent } from "./agentStore.ts";

interface Row {
  id: number;
  title: string;
  /** Where the words looked for are, else when it was. */
  detail: string;
}

export function SessionList() {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const { sessions, current } = useAgent();
  const behind = useBackground((state) => state.tasks);
  const title =
    sessions.find((session) => session.id === current)?.title ??
    behind.flatMap((task) => (task.session === current && current !== null ? [t("ai.agent.background.named", { title: titleOf(task) })] : []))[0];
  return (
    <Popover label={t("ai.agent.sessions.title")} open={open} onOpenChange={setOpen} content={<Choice onDone={() => setOpen(false)} />}>
      <button
        type="button"
        aria-label={t("ai.agent.sessions.title")}
        className="flex h-control-sm w-full cursor-pointer items-center gap-1 rounded-control border border-border bg-surface px-2 text-left text-xs text-fg outline-none focus-visible:ring-2 focus-visible:ring-ring"
      >
        <span className={cn("min-w-0 flex-1 truncate", !title && "text-fg-subtle")}>{title ?? t("ai.agent.newSession")}</span>
        <ChevronDown size={14} className="shrink-0 text-fg-muted" />
      </button>
    </Popover>
  );
}

function Choice({ onDone }: { onDone: () => void }) {
  const { t, i18n } = useTranslation();
  const { sessions, current } = useAgent();
  const behind = useBackground((state) => state.tasks);
  const [query, setQuery] = useState("");
  /** What the last search found, by session; none while nothing is looked for. */
  const [hits, setHits] = useState<Map<number, string> | null>(null);
  const [active, setActive] = useState(0);
  const words = query.trim();

  useEffect(() => {
    if (!words) {
      setHits(null);
      return undefined;
    }
    let live = true;
    const timer = setTimeout(() => {
      void searchSessions(words).then((found) => {
        if (!live) return;
        setHits(new Map(found.map((hit) => [hit.session, hit.text])));
        setActive(0);
      });
    }, 120);
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [words]);

  const time = new Intl.DateTimeFormat(i18n.language, { dateStyle: "medium", timeStyle: "short" });
  const low = words.toLowerCase();
  const rows: Row[] = [
    ...sessions.flatMap((session) =>
      hits && !hits.has(session.id) ? [] : [{ id: session.id, title: session.title, detail: hits?.get(session.id) || time.format(session.updated) }],
    ),
    // Those of background tasks are told by their title only: they belong to a copy of the project.
    ...behind.flatMap((task) => {
      const title = t("ai.agent.background.named", { title: titleOf(task) });
      return task.session && (!hits || title.toLowerCase().includes(low)) ? [{ id: task.session, title, detail: "" }] : [];
    }),
  ];
  const at = Math.min(active, Math.max(0, rows.length - 1));
  const pick = (row: Row) => {
    onDone();
    void openSession(row.id);
  };
  const onKey = (event: KeyboardEvent) => {
    if (event.nativeEvent.isComposing || !rows.length) return;
    const row = rows[at];
    if (event.key === "ArrowDown") setActive((at + 1) % rows.length);
    else if (event.key === "ArrowUp") setActive((at + rows.length - 1) % rows.length);
    else if (event.key === "Enter" && row) pick(row);
    else return;
    event.preventDefault();
  };

  return (
    <div className="flex h-80 w-80 flex-col gap-2 p-2">
      <Input autoFocus size="sm" aria-label={t("ai.agent.sessions.search")} placeholder={t("ai.agent.sessions.search")} value={query} onValueChange={setQuery} onKeyDown={onKey} />
      {rows.length ? (
        <ul role="listbox" aria-label={t("ai.agent.sessions.title")} className="min-h-0 flex-1 overflow-auto">
          {rows.map((row, i) => (
            <li
              key={row.id}
              role="option"
              aria-selected={row.id === current}
              ref={i === at ? (item) => item?.scrollIntoView({ block: "nearest" }) : undefined}
              onClick={() => pick(row)}
              className={cn("cursor-pointer rounded-control px-2 py-1.5 text-xs hover:bg-hover", i === at && "bg-active")}
            >
              <p className="truncate text-fg" title={row.title}>
                {row.title}
              </p>
              {row.detail ? <p className="truncate text-[11px] text-fg-muted">{row.detail}</p> : null}
            </li>
          ))}
        </ul>
      ) : (
        <p className="px-2 py-1 text-xs text-fg-muted">{t(words ? "ai.agent.sessions.none" : "ai.agent.sessions.empty")}</p>
      )}
    </div>
  );
}
