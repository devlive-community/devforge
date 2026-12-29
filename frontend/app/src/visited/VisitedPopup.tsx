import { cn, toast } from "@devforge/ui";
import { ItemIcon } from "@devforge/plugin-ui";
import { Bookmark, Search, X } from "lucide-react";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";

import { activeTab } from "../editor/layout.ts";
import { openFile, useEditor } from "../editor/store.ts";
import { decorationClass, decorationOf } from "../files/decorationIndex.ts";
import { useDecorations } from "../files/decorations.ts";
import { bookmarkRows, firstRow, recentRows, type VisitedRow } from "./rows.ts";
import { bookmarksOf, setFileBookmarks, useVisited } from "./store.ts";

/** The files shown lately, or the project's bookmarks, to go back to. */
export function VisitedPopup() {
  const { t } = useTranslation();
  const { open, edited, files, bookmarked } = useVisited();
  const marks = useDecorations((state) => state.index);
  const [query, setQuery] = useState("");
  const [wanted, setActive] = useState(0);
  const list = useRef<HTMLUListElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const recent = open === "recent";
  const rows = useMemo(() => (recent ? recentRows(files, edited, query.trim()) : bookmarkRows(bookmarked, query.trim())), [recent, files, edited, bookmarked, query]);
  // The list may have become shorter in this very frame.
  const active = Math.max(0, Math.min(wanted, rows.length - 1));

  // Before the list is painted: a key pressed at once must not reach the file behind it.
  useLayoutEffect(() => {
    if (!open) return;
    setQuery("");
    input.current?.focus();
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const { files: latest } = useVisited.getState();
    const shown = activeTab(useEditor.getState().layout)?.document.path;
    setActive(open === "recent" && !query.trim() ? firstRow(recentRows(latest, edited, ""), shown) : 0);
  }, [open, edited, query]);

  useEffect(() => {
    list.current?.querySelector(`[data-index="${active}"]`)?.scrollIntoView({ block: "nearest" });
  }, [active]);

  if (!open) return null;
  const close = () => useVisited.setState({ open: null });
  const go = (row: VisitedRow | undefined) => {
    if (!row) return;
    if (!row.exists) {
      toast({ title: t("visited.gone", { name: row.name }), tone: "warning" });
      return;
    }
    close();
    void openFile(row.path, row.line === undefined ? {} : { reveal: { line: row.line - 1, from: 0, to: 0 } });
  };
  const remove = (row: VisitedRow | undefined) => {
    if (row?.line === undefined) return;
    setFileBookmarks(row.path, bookmarksOf(row.path).filter(({ line }) => line !== row.line));
    setActive((i) => Math.max(0, Math.min(i, rows.length - 2)));
    input.current?.focus();
  };
  const title = t(recent ? "visited.recent" : "visited.bookmarks");
  const empty = query.trim() ? "visited.nothing" : !recent ? "visited.noBookmarks" : edited ? "visited.noEdited" : "visited.noFiles";

  return (
    <div className="fixed inset-0 z-modal flex justify-center bg-overlay pt-[12vh]" onPointerDown={(event) => event.target === event.currentTarget && close()}>
      <div
        role="dialog"
        aria-label={title}
        className="flex h-[420px] max-h-[60vh] w-[640px] max-w-[90vw] animate-pop-in flex-col overflow-hidden rounded-popover bg-elevated shadow-modal"
        onKeyDown={(event) => {
          if (event.key === "Escape") close();
          else if (event.key === "ArrowDown") setActive((i) => Math.min(rows.length - 1, i + 1));
          else if (event.key === "ArrowUp") setActive((i) => Math.max(0, i - 1));
          else if (event.key === "Enter") go(rows[active]);
          else if (event.key === "Delete" && !recent && !query) remove(rows[active]);
          else return;
          event.preventDefault();
        }}
      >
        <div className="flex h-9 shrink-0 items-center gap-2 px-3 text-[13px]">
          <span className="flex-1 font-medium text-fg">{title}</span>
          {recent && (
            <button
              type="button"
              aria-pressed={edited}
              tabIndex={-1}
              onClick={() => {
                useVisited.setState({ edited: !edited });
                input.current?.focus();
              }}
              className={cn("h-6 cursor-default rounded-control px-2 text-xs outline-none", edited ? "bg-primary-soft text-primary" : "text-fg-muted hover:bg-hover hover:text-fg")}
            >
              {t("visited.edited")}
            </button>
          )}
        </div>
        <div className="flex shrink-0 items-center gap-2 border-t border-border px-3">
          <Search size={15} className="shrink-0 text-fg-muted" />
          <input
            ref={input}
            aria-label={t("visited.filter")}
            placeholder={t("visited.filter")}
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            className="h-9 flex-1 bg-transparent text-[13px] text-fg outline-none placeholder:text-fg-subtle"
          />
        </div>
        <ul ref={list} role="listbox" aria-label={title} className="min-h-0 flex-1 overflow-auto border-t border-border p-1">
          {rows.length === 0 && <li className="px-3 py-4 text-center text-[13px] text-fg-muted">{t(empty)}</li>}
          {rows.map((row, index) => (
            <li
              key={row.key}
              role="option"
              data-index={index}
              aria-selected={index === active}
              onPointerMove={() => setActive(index)}
              onClick={() => go(row)}
              className={cn("group flex h-8 cursor-default items-center gap-2 rounded-control px-2 text-[13px]", index === active && "bg-primary-soft", row.exists ? "text-fg" : "text-fg-subtle")}
            >
              <span className="shrink-0 text-fg-muted">{recent ? <ItemIcon name="file-text" file={row.name} /> : <Bookmark size={14} />}</span>
              <span className={cn("shrink-0 truncate", row.exists && decorationClass(decorationOf(marks, row.path)))}>
                {row.name}
                {row.line !== undefined && <span className="text-fg-muted">:{row.line}</span>}
              </span>
              {row.text !== undefined && <span className="min-w-0 flex-1 truncate font-mono text-xs text-fg-muted">{row.text}</span>}
              <span className={cn("min-w-0 truncate text-xs text-fg-subtle", row.text === undefined ? "flex-1" : "max-w-[40%] shrink")}>{row.folder}</span>
              {row.line !== undefined && (
                <button
                  type="button"
                  tabIndex={-1}
                  aria-label={t("visited.remove")}
                  title={t("visited.remove")}
                  onClick={(event) => {
                    event.stopPropagation();
                    remove(row);
                  }}
                  className={cn("shrink-0 cursor-default rounded-control p-0.5 text-fg-muted outline-none hover:bg-hover hover:text-fg", index !== active && "invisible")}
                >
                  <X size={13} />
                </button>
              )}
            </li>
          ))}
        </ul>
      </div>
    </div>
  );
}
