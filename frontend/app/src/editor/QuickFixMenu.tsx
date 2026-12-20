import { cn } from "@devforge/ui";
import { Lightbulb } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { create } from "zustand";

import { pluginText } from "../i18n.ts";

/** A fix a language service offers for the problems at the cursor. */
export interface QuickFix {
  id: string;
  /** A message of the service's plugin. */
  title: string;
  params?: Record<string, unknown>;
}

interface MenuState {
  plugin: string | null;
  fixes: QuickFix[];
  done: ((fix: QuickFix | null) => void) | null;
}

const useMenu = create<MenuState>()(() => ({ plugin: null, fixes: [], done: null }));

/** Lets the user pick one of `fixes` of `plugin`; `null` when the menu was closed. */
export function chooseQuickFix(plugin: string, fixes: QuickFix[]): Promise<QuickFix | null> {
  useMenu.getState().done?.(null);
  return new Promise((resolve) => {
    useMenu.setState({ plugin, fixes, done: resolve });
  });
}

function finish(fix: QuickFix | null) {
  const { done } = useMenu.getState();
  useMenu.setState({ plugin: null, fixes: [], done: null });
  done?.(fix);
}

/** Code > Show Quick Fixes: the fixes for the problems at the cursor, one per row. */
export function QuickFixMenu() {
  const { t } = useTranslation();
  const { plugin, fixes } = useMenu();
  const [active, setActive] = useState(0);
  const list = useRef<HTMLUListElement>(null);

  useEffect(() => {
    if (!plugin) return;
    setActive(0);
    requestAnimationFrame(() => list.current?.focus());
  }, [plugin, fixes]);

  if (!plugin) return null;
  const title = t("editor.quickFix.title");

  return (
    <div className="fixed inset-0 z-modal flex justify-center bg-overlay pt-[12vh]" onPointerDown={(event) => event.target === event.currentTarget && finish(null)}>
      <div role="dialog" aria-label={title} className="flex h-fit max-h-[60vh] w-[420px] max-w-[90vw] animate-pop-in flex-col overflow-hidden rounded-popover bg-elevated shadow-modal">
        <div className="flex h-9 shrink-0 items-center px-3 text-[13px] font-medium text-fg">{title}</div>
        <ul
          ref={list}
          role="listbox"
          tabIndex={0}
          aria-label={title}
          aria-activedescendant={`quick-fix-${active}`}
          onKeyDown={(event) => {
            if (event.key === "Escape") finish(null);
            else if (event.key === "ArrowDown") setActive((i) => Math.min(fixes.length - 1, i + 1));
            else if (event.key === "ArrowUp") setActive((i) => Math.max(0, i - 1));
            else if (event.key === "Enter") {
              const fix = fixes[active];
              if (fix) finish(fix);
            } else return;
            event.preventDefault();
          }}
          className="min-h-0 flex-1 overflow-auto border-t border-border p-1 outline-none"
        >
          {fixes.map((fix, index) => (
            <li
              key={fix.id}
              id={`quick-fix-${index}`}
              role="option"
              aria-selected={index === active}
              onPointerMove={() => setActive(index)}
              onClick={() => finish(fix)}
              className={cn("flex h-7 cursor-default items-center gap-2 rounded-control px-2 text-[13px] text-fg", index === active && "bg-primary-soft")}
            >
              <Lightbulb size={14} className="shrink-0 text-warning" aria-hidden />
              <span className="min-w-0 flex-1 truncate">{pluginText(plugin, fix.title, fix.params)}</span>
            </li>
          ))}
        </ul>
      </div>
    </div>
  );
}
