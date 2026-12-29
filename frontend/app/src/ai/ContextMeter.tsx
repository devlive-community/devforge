// How much of what the model takes in the session shown fills; choosing it opens where the size
// is set. The size is the one that counts now: changing it counts for a task that runs, too.

import { cn } from "@devforge/ui";
import { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";

import { openSettings } from "../settings/store.ts";
import type { Step } from "./agentModel.ts";
import { roomOf, useAgent, type Room } from "./agentStore.ts";
import { contextOf } from "./trace.ts";

export function ContextMeter({ steps }: { steps: readonly Step[] }) {
  const { t, i18n } = useTranslation();
  const { route, routes } = useAgent();
  const [room, setRoom] = useState<Room | null>(null);
  const last = useMemo(() => contextOf(steps), [steps]);
  const told = last !== null;
  // `routes` is read again whenever a setting of the AI changes.
  useEffect(() => {
    if (!told) return undefined;
    let live = true;
    void roomOf(route).then((now) => live && setRoom(now));
    return () => {
      live = false;
    };
  }, [told, route, routes]);
  if (!last) return null;
  const context = { used: last.used, size: room?.context ?? last.size, compactAt: room?.compactAt ?? last.compactAt };
  const short = new Intl.NumberFormat(i18n.language, { notation: "compact", maximumFractionDigits: 1 });
  const share = Math.min(1, context.used / context.size);
  return (
    <button
      type="button"
      title={t("ai.agent.context.hint", { at: short.format(context.compactAt) })}
      onClick={() => openSettings("ai#models")}
      className="flex items-center gap-2 rounded px-0.5 text-[11px] text-fg-muted hover:text-fg focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
    >
      <span className="shrink-0 tabular-nums">{t("ai.agent.context.used", { used: short.format(context.used), size: short.format(context.size) })}</span>
      <span aria-hidden className="h-1 min-w-0 flex-1 overflow-hidden rounded-full bg-hover">
        <span className={cn("block h-full rounded-full", context.used >= context.compactAt * 0.9 ? "bg-warning" : "bg-primary")} style={{ width: `${share * 100}%` }} />
      </span>
    </button>
  );
}
