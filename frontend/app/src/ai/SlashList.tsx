// The commands and skills whose name the text begins with, above the composer: those every
// project has and the project's own. It says so when there is none, and how to add one.

import { cn } from "@devforge/ui";
import { useTranslation } from "react-i18next";

import type { SlashEntry } from "./agentModel.ts";

type Builtin = "explain" | "fix" | "init" | "investigate" | "review" | "test";

interface Props {
  entries: SlashEntry[];
  /** Where the project keeps its own. */
  folder: string;
  active: number;
  onPick: (entry: SlashEntry) => void;
}

export function SlashList({ entries, folder, active, onPick }: Props) {
  const { t } = useTranslation();
  return (
    <div className="shrink-0 border-t border-border text-xs">
      {entries.length === 0 ? (
        <p className="px-2 py-1.5 text-fg-muted">{t("ai.agent.slash.none")}</p>
      ) : (
        <ul role="listbox" aria-label={t("ai.agent.slash.title")} className="max-h-48 overflow-auto py-1">
          {entries.map((entry, i) => {
            const about = entry.kind === "builtin" ? t(`ai.agent.slash.about.${entry.name as Builtin}`) : entry.description;
            return (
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
                <span className="max-w-[60%] shrink-0 truncate font-mono text-fg">
                  /{entry.name}
                  {entry.arguments ? <span className="text-fg-subtle"> {entry.arguments}</span> : null}
                </span>
                <span className="min-w-0 flex-1 truncate text-fg-muted" title={about}>
                  {about}
                </span>
                <span className="shrink-0 text-fg-subtle">{t(`ai.agent.slash.${entry.kind}`)}</span>
              </li>
            );
          })}
        </ul>
      )}
      <p className="border-t border-border px-2 py-1 text-[11px] text-fg-subtle">{t("ai.agent.slash.hint", { folder })}</p>
    </div>
  );
}
