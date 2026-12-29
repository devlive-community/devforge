import { useEffect, useRef, useState, type DragEvent } from "react";
import { displayPath } from "@devforge/editor";
import { ItemIcon } from "@devforge/plugin-ui";
import { IconButton, Tooltip, cn } from "@devforge/ui";
import { X } from "lucide-react";
import { useTranslation } from "react-i18next";

import { menuPoint, openContextMenu } from "../chrome/contextMenu.tsx";
import { decorationClass, decorationOf } from "../files/decorationIndex.ts";
import { useDecorations } from "../files/decorations.ts";
import { LayoutButtons } from "../preview/LayoutButtons.tsx";
import { isPictureTab, type Group } from "./layout.ts";
import { activateTab, closeTab, dropTab, pinTab, useDraggedTab, useEditor } from "./store.ts";

/**
 * The tabs of one editor group. Click shows, double click keeps a preview, middle click closes;
 * a tab dragged goes where it is dropped, here or in another group.
 */
export function TabBar({ group, focused }: { group: Group; focused: boolean }) {
  const { t } = useTranslation();
  const dirty = useEditor((state) => state.dirty);
  // Names take the color of their file's mark (its state in version control).
  const marks = useDecorations((state) => state.index);
  const strip = useRef<HTMLDivElement>(null);
  // Before which tab the one dragged over the strip would go.
  const [at, setAt] = useState<number | null>(null);
  const over = (event: DragEvent) => {
    if (!useDraggedTab.getState().tab) return;
    event.preventDefault();
    event.dataTransfer.dropEffect = "move";
    const tabs = [...(strip.current?.querySelectorAll('[role="tab"]') ?? [])];
    setAt(tabs.filter((tab) => {
      const box = tab.getBoundingClientRect();
      return box.left + box.width / 2 < event.clientX;
    }).length);
  };
  // The tab shown is in view, however many there are.
  useEffect(() => {
    strip.current?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [group.active]);
  const active = group.tabs.find((tab) => tab.key === group.active);
  return (
    <div className="flex h-8 shrink-0 border-b border-border bg-chrome">
    <div
      ref={strip}
      role="tablist"
      onDragOver={over}
      onDragLeave={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget as Element | null)) setAt(null);
      }}
      onDrop={(event) => {
        if (at === null) return;
        event.preventDefault();
        setAt(null);
        void dropTab(group.id, at);
      }}
      className="flex min-w-0 flex-1 items-stretch overflow-x-auto [scrollbar-width:none]"
    >
      {group.tabs.map((tab, index) => {
        const active = tab.key === group.active;
        const modified = dirty[tab.document.id] ?? false;
        return (
          <Tooltip key={tab.key} content={displayPath(tab.document.path)} placement="bottom">
          <div
            role="tab"
            aria-selected={active}
            tabIndex={active ? 0 : -1}
            draggable
            onDragStart={(event) => {
              event.dataTransfer.effectAllowed = "copyMove";
              // Not as text, which an editor would take.
              event.dataTransfer.setData("application/x-devforge-tab", tab.key);
              event.dataTransfer.setData("application/x-devforge-path", tab.document.path);
              // The page changes only once the drag has begun, or the browser gives it up.
              setTimeout(() => useDraggedTab.setState({ tab: { group: group.id, key: tab.key } }), 0);
            }}
            onDragEnd={() => {
              setAt(null);
              useDraggedTab.setState({ tab: null });
            }}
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
              "group/tab relative flex max-w-60 shrink-0 cursor-default items-center gap-1.5 border-r border-border pr-1 pl-2.5 text-[13px] outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset",
              active ? "bg-surface text-fg" : "text-fg-muted hover:bg-hover",
              (at === index || (at === group.tabs.length && index === at - 1)) &&
                "before:absolute before:inset-y-0 before:z-10 before:w-0.5 before:bg-primary",
              at === index ? "before:left-0" : "before:right-0",
              active && focused && "after:absolute after:inset-x-0 after:bottom-0 after:h-0.5 after:bg-primary",
            )}
          >
            <ItemIcon name="file" file={tab.document.name} />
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
    {active && !isPictureTab(active) && active.binary === undefined && <LayoutButtons key={active.key} tab={active} />}
    </div>
  );
}
