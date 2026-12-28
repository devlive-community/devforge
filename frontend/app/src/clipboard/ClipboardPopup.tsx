import { cn, toast } from "@devforge/ui";
import { ClipboardList, Search, X } from "lucide-react";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";

import { matching, summary } from "./history.ts";
import { choose, close, forget, useClipboard } from "./store.ts";

/** The most of a text the preview shows. */
const PREVIEW = 5000;

/** What was copied lately, to paste one of it at the cursor. */
export function ClipboardPopup() {
  const { t } = useTranslation();
  const { open, history } = useClipboard();
  const [query, setQuery] = useState("");
  const [wanted, setActive] = useState(0);
  const list = useRef<HTMLUListElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const rows = useMemo(() => matching(history, query), [history, query]);
  const active = Math.max(0, Math.min(wanted, rows.length - 1));

  // Before the list is painted: a key pressed at once must not reach the file behind it.
  useLayoutEffect(() => {
    if (!open) return;
    setQuery("");
    setActive(0);
    input.current?.focus();
  }, [open]);

  useEffect(() => {
    list.current?.querySelector(`[data-index="${active}"]`)?.scrollIntoView({ block: "nearest" });
  }, [active]);

  if (!open) return null;
  const take = (text: string | undefined) => {
    if (text !== undefined && !choose(text)) toast({ title: t("clipboard.noPlace"), tone: "warning" });
  };
  const remove = (text: string | undefined) => {
    if (text !== undefined) forget(text);
    input.current?.focus();
  };
  const shown = rows[active];

  return (
    <div className="fixed inset-0 z-modal flex justify-center bg-overlay pt-[12vh]" onPointerDown={(event) => event.target === event.currentTarget && close()}>
      <div
        role="dialog"
        aria-label={t("clipboard.title")}
        className="flex h-[420px] max-h-[60vh] w-[760px] max-w-[90vw] animate-pop-in flex-col overflow-hidden rounded-popover bg-elevated shadow-modal"
        onKeyDown={(event) => {
          if (event.nativeEvent.isComposing) return;
          if (event.key === "Escape") close();
          else if (event.key === "ArrowDown") setActive(Math.min(rows.length - 1, active + 1));
          else if (event.key === "ArrowUp") setActive(Math.max(0, active - 1));
          else if (event.key === "Enter") take(shown);
          else if (event.key === "Delete" && !query) remove(shown);
          else return;
          event.preventDefault();
        }}
      >
        <div className="flex h-9 shrink-0 items-center px-3 text-[13px] font-medium text-fg">{t("clipboard.title")}</div>
        <div className="flex shrink-0 items-center gap-2 border-t border-border px-3">
          <Search size={15} className="shrink-0 text-fg-muted" />
          <input
            ref={input}
            aria-label={t("clipboard.filter")}
            placeholder={t("clipboard.filter")}
            value={query}
            onChange={(event) => {
              setQuery(event.target.value);
              setActive(0);
            }}
            className="h-9 flex-1 bg-transparent text-[13px] text-fg outline-none placeholder:text-fg-subtle"
          />
        </div>
        <div className="flex min-h-0 flex-1 border-t border-border">
          <ul ref={list} role="listbox" aria-label={t("clipboard.title")} className="min-w-0 flex-1 overflow-auto p-1">
            {rows.length === 0 && <li className="px-3 py-4 text-center text-[13px] text-fg-muted">{t(query.trim() ? "clipboard.nothing" : "clipboard.empty")}</li>}
            {rows.map((text, index) => {
              const { line, lines } = summary(text);
              return (
                <li
                  key={text}
                  role="option"
                  data-index={index}
                  aria-selected={index === active}
                  onPointerMove={() => setActive(index)}
                  onClick={() => take(text)}
                  className={cn("flex h-8 cursor-default items-center gap-2 rounded-control px-2 text-[13px] text-fg", index === active && "bg-primary-soft")}
                >
                  <ClipboardList size={14} className="shrink-0 text-fg-muted" />
                  <span className="min-w-0 flex-1 truncate font-mono text-xs">{line}</span>
                  {lines > 1 && <span className="shrink-0 text-xs text-fg-subtle">{t("clipboard.lines", { count: lines })}</span>}
                  <button
                    type="button"
                    tabIndex={-1}
                    aria-label={t("clipboard.remove")}
                    title={t("clipboard.remove")}
                    onClick={(event) => {
                      event.stopPropagation();
                      remove(text);
                    }}
                    className={cn("shrink-0 cursor-default rounded-control p-0.5 text-fg-muted outline-none hover:bg-hover hover:text-fg", index !== active && "invisible")}
                  >
                    <X size={13} />
                  </button>
                </li>
              );
            })}
          </ul>
          <pre className="w-1/2 overflow-auto border-l border-border p-3 font-mono text-xs text-fg-muted">{shown?.slice(0, PREVIEW)}</pre>
        </div>
      </div>
    </div>
  );
}
