import { useEffect, useRef } from "react";
import { displayPath } from "@devforge/editor";
import { IconButton, Tooltip, cn } from "@devforge/ui";
import { X } from "lucide-react";
import { useTranslation } from "react-i18next";

import { menuPoint, openContextMenu } from "../chrome/contextMenu.tsx";
import { decorationClass, decorationOf } from "../files/decorationIndex.ts";
import { useDecorations } from "../files/decorations.ts";
import type { Group } from "./layout.ts";
import { activateTab, closeTab, pinTab, useEditor } from "./store.ts";

/** The tabs of one editor group. Click shows, double click keeps a preview, middle click closes. */
export function TabBar({ group, focused }: { group: Group; focused: boolean }) {
  const { t } = useTranslation();
  const dirty = useEditor((state) => state.dirty);
  // Names take the color of their file's mark (its state in version control).
  const marks = useDecorations((state) => state.index);
  const strip = useRef<HTMLDivElement>(null);
  // The tab shown is in view, however many there are.
  useEffect(() => {
    strip.current?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [group.active]);
  return (
    <div ref={strip} role="tablist" className="flex h-8 shrink-0 items-stretch overflow-x-auto border-b border-border bg-chrome [scrollbar-width:none]">
      {group.tabs.map((tab) => {
        const active = tab.key === group.active;
        const modified = dirty[tab.document.id] ?? false;
        return (
          <Tooltip key={tab.key} content={displayPath(tab.document.path)} placement="bottom">
          <div
            role="tab"
            aria-selected={active}
            tabIndex={active ? 0 : -1}
            onClick={() => activateTab(group.id, tab.key)}
            onDoubleClick={() => pinTab(group.id, tab.key)}
            onAuxClick={(event) => {
              if (event.button === 1) void closeTab(group.id, tab.key);
            }}
            onContextMenu={(event) => {
              event.preventDefault();
              void openContextMenu("EditorTab.Popup", menuPoint(event), {
                context: { "tab.path": tab.document.path, "tab.preview": tab.preview },
                args: { group: group.id, tab: tab.key, path: tab.document.path },
              });
            }}
            onKeyDown={(event) => {
              if (event.key === "Enter" || event.key === " ") activateTab(group.id, tab.key);
            }}
            className={cn(
              "group/tab relative flex max-w-60 shrink-0 cursor-default items-center gap-1.5 border-r border-border pr-1 pl-3 text-[13px] outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset",
              active ? "bg-surface text-fg" : "text-fg-muted hover:bg-hover",
              active && focused && "after:absolute after:inset-x-0 after:bottom-0 after:h-0.5 after:bg-primary",
            )}
          >
            <span className={cn("truncate", tab.preview && "italic", decorationClass(decorationOf(marks, tab.document.path)))}>
              {tab.document.name}
            </span>
            <span className="relative flex size-5 items-center justify-center">
              {modified && (
                <span
                  aria-label={t("editor.modified")}
                  className="size-1.5 rounded-full bg-fg-muted group-hover/tab:hidden"
                />
              )}
              <IconButton
                size="sm"
                noTooltip
                label={t("editor.closeTab", { name: tab.document.name })}
                icon={<X size={12} />}
                className={cn(
                  "absolute inset-0 size-5",
                  !active && "opacity-0 group-hover/tab:opacity-100",
                  modified && "opacity-0 group-hover/tab:opacity-100",
                )}
                onClick={(event) => {
                  event.stopPropagation();
                  void closeTab(group.id, tab.key);
                }}
              />
            </span>
          </div>
          </Tooltip>
        );
      })}
    </div>
  );
}
