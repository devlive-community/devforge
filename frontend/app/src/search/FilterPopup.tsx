import { cn } from "@devforge/ui";
import { Search, X } from "lucide-react";
import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";

export interface PopupRow {
  key: string;
  icon: ReactNode;
  name: string;
  detail?: string;
  /** Classes of the name, such as the color of its mark. */
  className?: string;
}

export interface FilterPopupProps {
  title: string;
  filter: string;
  query: string;
  onQuery(query: string): void;
  rows: PopupRow[];
  /** What is said when there are no rows. */
  empty: string;
  onChoose(index: number): void;
  onClose(): void;
  /** Rows can be removed, by a button with this label or the Delete key. */
  remove?: { label: string; run(index: number): void };
}

/** A list to pick from by typing, in the middle of the window. */
export function FilterPopup({ title, filter, query, onQuery, rows, empty, onChoose, onClose, remove }: FilterPopupProps) {
  const [wanted, setActive] = useState(0);
  const list = useRef<HTMLUListElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const active = Math.max(0, Math.min(wanted, rows.length - 1));

  // Before the list is painted: a key pressed at once must not reach the file behind it.
  useLayoutEffect(() => input.current?.focus(), []);
  useEffect(() => setActive(0), [query]);
  useEffect(() => {
    list.current?.querySelector(`[data-index="${active}"]`)?.scrollIntoView({ block: "nearest" });
  }, [active]);

  return (
    <div className="fixed inset-0 z-modal flex justify-center bg-overlay pt-[12vh]" onPointerDown={(event) => event.target === event.currentTarget && onClose()}>
      <div
        role="dialog"
        aria-label={title}
        className="flex h-[420px] max-h-[60vh] w-[640px] max-w-[90vw] animate-pop-in flex-col overflow-hidden rounded-popover bg-elevated shadow-modal"
        onKeyDown={(event) => {
          if (event.nativeEvent.isComposing) return;
          if (event.key === "Escape") onClose();
          else if (event.key === "ArrowDown") setActive(Math.min(rows.length - 1, active + 1));
          else if (event.key === "ArrowUp") setActive(Math.max(0, active - 1));
          else if (event.key === "Enter") {
            if (rows.length > 0) onChoose(active);
          } else if (event.key === "Delete" && remove && !query && rows.length > 0) remove.run(active);
          else return;
          event.preventDefault();
        }}
      >
        <div className="flex h-9 shrink-0 items-center px-3 text-[13px] font-medium text-fg">
          <span className="truncate">{title}</span>
        </div>
        <div className="flex shrink-0 items-center gap-2 border-t border-border px-3">
          <Search size={15} className="shrink-0 text-fg-muted" />
          <input
            ref={input}
            aria-label={filter}
            placeholder={filter}
            value={query}
            onChange={(event) => onQuery(event.target.value)}
            className="h-9 flex-1 bg-transparent text-[13px] text-fg outline-none placeholder:text-fg-subtle"
          />
        </div>
        <ul ref={list} role="listbox" aria-label={title} className="min-h-0 flex-1 overflow-auto border-t border-border p-1">
          {rows.length === 0 && <li className="px-3 py-4 text-center text-[13px] text-fg-muted">{empty}</li>}
          {rows.map((row, index) => (
            <li
              key={row.key}
              role="option"
              data-index={index}
              aria-selected={index === active}
              onPointerMove={() => setActive(index)}
              onClick={() => onChoose(index)}
              className={cn("flex h-8 cursor-default items-center gap-2 rounded-control px-2 text-[13px] text-fg", index === active && "bg-primary-soft")}
            >
              <span className="shrink-0 text-fg-muted">{row.icon}</span>
              <span className={cn("shrink-0 truncate", row.className)}>{row.name}</span>
              <span className="min-w-0 flex-1 truncate text-xs text-fg-subtle">{row.detail}</span>
              {remove && (
                <button
                  type="button"
                  tabIndex={-1}
                  aria-label={remove.label}
                  title={remove.label}
                  onClick={(event) => {
                    event.stopPropagation();
                    remove.run(index);
                    input.current?.focus();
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
