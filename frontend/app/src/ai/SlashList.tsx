// The commands and skills of the project whose name the text begins with, above the composer.

import { cn } from "@devforge/ui";
import { useTranslation } from "react-i18next";

import type { SlashEntry } from "./agentModel.ts";

export function SlashList({ entries, active, onPick }: { entries: SlashEntry[]; active: number; onPick: (entry: SlashEntry) => void }) {
  const { t } = useTranslation();
  if (entries.length === 0) return null;
  return (
    <ul role="listbox" aria-label={t("ai.agent.slash.title")} className="max-h-48 shrink-0 overflow-auto border-t border-border py-1 text-xs">
      {entries.map((entry, i) => (
        <li
          key={entry.name}
          role="option"
          aria-selected={i === active}
          ref={i === active ? (item) => item?.scrollIntoView({ block: "nearest" }) : undefined}
          // The text keeps the keys.
          onMouseDown={(event) => event.preventDefault()}
          onClick={() => onPick(entry)}
          className={cn("flex cursor-pointer items-baseline gap-2 px-2 py-1 hover:bg-hover", i === active && "bg-active")}
        >
          <span className="shrink-0 font-mono text-fg">/{entry.name}</span>
          <span className="min-w-0 flex-1 truncate text-fg-muted" title={entry.description}>
            {entry.description}
          </span>
          <span className="shrink-0 text-fg-subtle">{t(`ai.agent.slash.${entry.kind}`)}</span>
        </li>
      ))}
    </ul>
  );
}
