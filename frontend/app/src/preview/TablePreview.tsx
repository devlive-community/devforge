// A CSV file as a table beside its text: ordered by a column, filtered by what is typed. A
// click on a row shows its line in the text. Only the rows in sight are drawn.

import type { Editor } from "@devforge/editor";
import { Empty, Input, cn } from "@devforge/ui";
import { useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";

import { PreviewPanel } from "./PreviewPanel.tsx";
import { arrange, parseTable } from "./table.ts";
import { useText } from "./useText.ts";

const ROW = 24;
/** Rows drawn above and below those in sight. */
const SPARE = 20;
const LEAST_COLUMN = 48;
const MOST_COLUMN = 320;

export function TablePreview({ editor }: { editor: Editor }) {
  const { t } = useTranslation();
  const text = useText(editor);
  const [words, setWords] = useState("");
  const [order, setOrder] = useState<{ column: number; descending: boolean } | null>(null);
  const [top, setTop] = useState(0);
  const pane = useRef<HTMLDivElement>(null);

  const all = useMemo(() => parseTable(text), [text]);
  const head = all[0];
  const rows = useMemo(
    () => arrange(all.slice(1), words.toLowerCase().split(/\s+/).filter(Boolean), order?.column ?? null, order?.descending ?? false),
    [all, words, order],
  );
  // Columns are as wide as the first rows need.
  const widths = useMemo(() => {
    const found: number[] = [];
    for (const row of all.slice(0, 200)) {
      row.cells.forEach((cell, i) => {
        found[i] = Math.min(MOST_COLUMN, Math.max(found[i] ?? LEAST_COLUMN, cell.length * 7.5 + 24));
      });
    }
    return found;
  }, [all]);
  const width = widths.reduce((sum, w) => sum + w, 0);

  const first = Math.max(0, Math.floor(top / ROW) - SPARE);
  const shown = rows.slice(first, first + Math.ceil((pane.current?.clientHeight ?? 800) / ROW) + 2 * SPARE);
  const sort = (column: number) =>
    setOrder((now) => (now?.column !== column ? { column, descending: false } : now.descending ? null : { column, descending: true }));

  return (
    <PreviewPanel>
      <div className="flex shrink-0 items-center gap-2 border-b border-border py-1.5 pr-12 pl-2">
        <div className="w-52">
          <Input size="sm" type="search" value={words} onValueChange={setWords} placeholder={t("editor.preview.filter")} aria-label={t("editor.preview.filter")} />
        </div>
        <span className="truncate text-xs text-fg-muted">{t("editor.preview.rows", { count: rows.length })}</span>
      </div>
      {head ? (
        <div ref={pane} onScroll={(event) => setTop(event.currentTarget.scrollTop)} className="min-h-0 flex-1 overflow-auto text-xs">
          <div role="table" aria-label={t("editor.preview.title")} aria-rowcount={rows.length + 1} style={{ width, minWidth: "100%" }}>
            <div role="row" style={{ height: ROW }} className="sticky top-0 z-10 flex bg-surface-2">
              {widths.map((w, i) => (
                <div
                  key={i}
                  role="columnheader"
                  aria-sort={order?.column === i ? (order.descending ? "descending" : "ascending") : "none"}
                  style={{ width: w }}
                  className="shrink-0 border-r border-b border-border"
                >
                  <button type="button" onClick={() => sort(i)} title={head.cells[i]} className="flex h-full w-full cursor-default items-center gap-1 px-2 text-left font-medium text-fg outline-none focus-visible:ring-2 focus-visible:ring-ring">
                    <span className="truncate">{head.cells[i]}</span>
                    {order?.column === i && <span aria-hidden>{order.descending ? "↓" : "↑"}</span>}
                  </button>
                </div>
              ))}
            </div>
            <div className="relative" style={{ height: rows.length * ROW }}>
              {shown.map((row, n) => (
                <div
                  key={row.line}
                  role="row"
                  style={{ top: (first + n) * ROW, height: ROW }}
                  className={cn("absolute flex min-w-full cursor-default hover:bg-hover")}
                  onClick={() => editor.reveal(row.line, 0, 0)}
                >
                  {widths.map((w, i) => (
                    <div key={i} role="cell" title={row.cells[i]} style={{ width: w, lineHeight: `${ROW - 1}px` }} className="shrink-0 truncate border-r border-b border-border px-2 text-fg">
                      {row.cells[i]}
                    </div>
                  ))}
                </div>
              ))}
            </div>
          </div>
        </div>
      ) : (
        <Empty title={t("editor.preview.noRows")} />
      )}
    </PreviewPanel>
  );
}
