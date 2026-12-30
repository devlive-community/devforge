import { cn } from "@devforge/ui";
import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { create } from "zustand";

import { OutlineIcon } from "./OutlineIcon.tsx";
import { activeCommands, type EditorCommands } from "./store.ts";
import { filterRows, flatten, type StructureRow } from "./structureRows.ts";

interface FileStructureState {
  open: boolean;
  rows: StructureRow[];
  editor: EditorCommands | null;
}

const useFileStructure = create<FileStructureState>()(() => ({ open: false, rows: [], editor: null }));

/** Shows the outline of the active editor's file, if an editor is active. */
export function showFileStructure(): void {
  const editor = activeCommands();
  if (!editor) return;
  useFileStructure.setState({ open: true, rows: flatten(editor.outline()), editor });
}

/** The file structure popup: the outline of the active file, filtered as the user types. */
export function FileStructure() {
  const { t } = useTranslation();
  const { open, rows, editor } = useFileStructure();
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  const input = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLUListElement>(null);
  const shown = filterRows(rows, query);

  useEffect(() => {
    if (!open) return;
    setQuery("");
    setActive(0);
    requestAnimationFrame(() => input.current?.focus());
  }, [open]);

  // An outline that comes from a language server may come while the popup is already open.
  useEffect(() => {
    if (!open || !editor || rows.length > 0) return;
    const timer = setInterval(() => {
      const found = flatten(editor.outline());
      if (found.length > 0) useFileStructure.setState({ rows: found });
    }, 300);
    return () => clearInterval(timer);
  }, [open, editor, rows]);

  useEffect(() => {
    list.current?.querySelector(`[data-index="${active}"]`)?.scrollIntoView({ block: "nearest" });
  }, [active]);

  if (!open) return null;
  const close = () => useFileStructure.setState({ open: false, editor: null });
  const go = (row: StructureRow | undefined) => {
    if (!row) return;
    close();
    editor?.goTo(row.from);
  };

  return (
    <div className="fixed inset-0 z-modal flex justify-center bg-overlay pt-[12vh]" onPointerDown={(event) => event.target === event.currentTarget && close()}>
      <div
        role="dialog"
        aria-label={t("action.fileStructure")}
        className="flex h-fit max-h-[60vh] w-[520px] max-w-[90vw] animate-pop-in flex-col overflow-hidden rounded-popover bg-elevated shadow-modal"
        onKeyDown={(event) => {
          if (event.key === "Escape") close();
          else if (event.key === "ArrowDown") setActive((i) => Math.min(shown.length - 1, i + 1));
          else if (event.key === "ArrowUp") setActive((i) => Math.max(0, i - 1));
          else if (event.key === "Enter") go(shown[active]);
          else return;
          event.preventDefault();
        }}
      >
        <input
          ref={input}
          aria-label={t("fileStructure.placeholder")}
          placeholder={t("fileStructure.placeholder")}
          value={query}
          onChange={(event) => {
            setQuery(event.target.value);
            setActive(0);
          }}
          className="h-10 bg-transparent px-3 text-[14px] text-fg outline-none placeholder:text-fg-subtle"
        />
        <ul ref={list} role="listbox" aria-label={t("action.fileStructure")} className="min-h-0 flex-1 overflow-auto border-t border-border p-1">
          {shown.length === 0 && (
            <li className="px-3 py-4 text-center text-[13px] text-fg-muted">{rows.length === 0 ? t("fileStructure.empty") : t("fileStructure.none")}</li>
          )}
          {shown.map((row, index) => (
            <li
              key={`${row.from}-${index}`}
              role="option"
              data-index={index}
              aria-selected={index === active}
              onPointerMove={() => setActive(index)}
              onClick={() => go(row)}
              style={{ paddingLeft: `${8 + (query.trim() ? 0 : row.depth * 16)}px` }}
              className={cn("flex h-7 cursor-default items-center gap-2 rounded-control pr-2 text-[13px] text-fg", index === active && "bg-primary-soft")}
            >
              <span className="shrink-0 text-fg-muted">
                <OutlineIcon kind={row.kind} />
              </span>
              <span className="truncate">{row.name}</span>
              {row.detail && <span className="min-w-0 flex-1 truncate text-xs text-fg-subtle">{row.detail}</span>}
            </li>
          ))}
        </ul>
      </div>
    </div>
  );
}
