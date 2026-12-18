import type { PlaceKind, Target } from "@devforge/editor";
import { cn } from "@devforge/ui";
import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { create } from "zustand";

import { placeRows, type PlaceRow } from "./placeRows.ts";

interface PlacePickerState {
  kind: PlaceKind | null;
  rows: PlaceRow[];
  open: ((target: Target) => void) | null;
  /** Shown instead of the kind's own title. */
  title?: string | undefined;
}

const usePlacePicker = create<PlacePickerState>()(() => ({ kind: null, rows: [], open: null }));

/** Lets the user pick one of the places a jump found, then shows it with `open`. */
export function choosePlace(targets: Target[], kind: PlaceKind, open: (target: Target) => void, title?: string): void {
  usePlacePicker.setState({ kind, rows: placeRows(targets), open, title });
}

const TITLES = {
  definition: "places.definition",
  implementation: "places.implementation",
  typeDefinition: "places.typeDefinition",
  references: "places.references",
} as const satisfies Record<PlaceKind, string>;

/** The places a jump found, one per row: the file, the line and its text. */
export function PlacePicker() {
  const { t } = useTranslation();
  const { kind, rows, open, title: own } = usePlacePicker();
  const [active, setActive] = useState(0);
  const list = useRef<HTMLUListElement>(null);

  useEffect(() => {
    if (!kind) return;
    setActive(0);
    requestAnimationFrame(() => list.current?.focus());
  }, [kind, rows]);

  useEffect(() => {
    list.current?.querySelector(`[data-index="${active}"]`)?.scrollIntoView({ block: "nearest" });
  }, [active]);

  if (!kind) return null;
  const close = () => usePlacePicker.setState({ kind: null, rows: [], open: null });
  const go = (row: PlaceRow | undefined) => {
    if (!row) return;
    close();
    open?.(row.target);
  };
  const title = own ?? t(TITLES[kind], { count: rows.length });

  return (
    <div className="fixed inset-0 z-modal flex justify-center bg-overlay pt-[12vh]" onPointerDown={(event) => event.target === event.currentTarget && close()}>
      <div role="dialog" aria-label={title} className="flex h-fit max-h-[60vh] w-[640px] max-w-[90vw] animate-pop-in flex-col overflow-hidden rounded-popover bg-elevated shadow-modal">
        <div className="flex h-9 shrink-0 items-center px-3 text-[13px] font-medium text-fg">{title}</div>
        <ul
          ref={list}
          role="listbox"
          tabIndex={0}
          aria-label={title}
          aria-activedescendant={`place-${active}`}
          onKeyDown={(event) => {
            if (event.key === "Escape") close();
            else if (event.key === "ArrowDown") setActive((i) => Math.min(rows.length - 1, i + 1));
            else if (event.key === "ArrowUp") setActive((i) => Math.max(0, i - 1));
            else if (event.key === "Enter") go(rows[active]);
            else return;
            event.preventDefault();
          }}
          className="min-h-0 flex-1 overflow-auto border-t border-border p-1 outline-none"
        >
          {rows.map((row, index) => (
            <li
              key={`${row.target.path}:${row.line}:${index}`}
              id={`place-${index}`}
              role="option"
              data-index={index}
              aria-selected={index === active}
              onPointerMove={() => setActive(index)}
              onClick={() => go(row)}
              className={cn("flex h-7 cursor-default items-center gap-2 rounded-control px-2 text-[13px] text-fg", index === active && "bg-primary-soft")}
            >
              <span className="shrink-0">
                {row.name}
                <span className="text-fg-muted">:{row.line}</span>
              </span>
              <span className="min-w-0 flex-1 truncate font-mono text-xs text-fg-muted">{row.preview}</span>
              <span className="min-w-0 max-w-[40%] shrink truncate text-xs text-fg-subtle [direction:rtl]">{row.folder}</span>
            </li>
          ))}
        </ul>
      </div>
    </div>
  );
}
