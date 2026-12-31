import { Kbd, Spinner, cn, toast } from "@devforge/ui";
import { ItemIcon } from "@devforge/plugin-ui";
import { Box, Command, FileText, Hash, Search, Settings } from "lucide-react";
import { Fragment, useEffect, useRef, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { create } from "zustand";

import { boot } from "../boot.ts";
import { keystrokes } from "../chrome/format.ts";
import { core } from "../dfp.ts";
import { runAction } from "../editor/saving.ts";
import { openFile } from "../editor/store.ts";
import { errorText } from "../errors.ts";
import { decorationClass, decorationOf } from "../files/decorationIndex.ts";
import { useDecorations } from "../files/decorations.ts";
import { openSettings } from "../settings/store.ts";
import { doubleShiftDetector } from "./doubleShift.ts";

type Category = "class" | "file" | "symbol" | "action" | "setting";

interface Hit {
  category: Category;
  title: string;
  detail: string;
  positions: number[];
  score: number;
  data: { path?: string; line?: number; from?: number; to?: number; id?: string; page?: string; key?: string };
  enabled: boolean;
  keybinding: string | null;
}

const TABS: { value: Category | null; label: string }[] = [
  { value: null, label: "search.all" },
  { value: "class", label: "search.classes" },
  { value: "file", label: "search.files" },
  { value: "symbol", label: "search.symbols" },
  { value: "action", label: "search.actions" },
  { value: "setting", label: "search.settings" },
];

const ICONS: Record<Category, ReactNode> = {
  class: <Box size={14} />,
  symbol: <Hash size={14} />,
  file: <FileText size={14} />,
  action: <Command size={14} />,
  setting: <Settings size={14} />,
};

/** Whether search is open, and the tab it opens on (`undefined` keeps the last one). */
export const useSearch = create<{ open: boolean; category?: Category | null | undefined }>()(() => ({ open: false }));

/** Opens search on the core's request (the menu) and on a double Shift. */
export async function connectSearch(): Promise<void> {
  const press = doubleShiftDetector();
  window.addEventListener(
    "keydown",
    (event) => {
      if (press(event.key, event.timeStamp, event.repeat)) useSearch.setState({ open: true });
    },
    true,
  );
  // Shift held for a click, twice, is choosing a range.
  for (const type of ["pointerdown", "wheel"]) window.addEventListener(type, (event) => press(type, event.timeStamp, false), { capture: true, passive: true });
  const client = await core();
  // Goto class, file or symbol opens on its tab; search everywhere keeps the last one.
  client?.subscribe("search/open", (params) => {
    const category = (params as { category?: Category } | null)?.category;
    useSearch.setState({ open: true, category });
  });
}

/** The title with the matched characters marked. */
function Highlighted({ text, positions }: { text: string; positions: number[] }) {
  if (positions.length === 0) return <>{text}</>;
  const marked = new Set(positions);
  const parts: ReactNode[] = [];
  let run = "";
  let runMarked = false;
  const flush = (key: number) => {
    if (!run) return;
    parts.push(
      runMarked ? (
        <mark key={key} className="bg-transparent font-semibold text-primary">
          {run}
        </mark>
      ) : (
        <Fragment key={key}>{run}</Fragment>
      ),
    );
    run = "";
  };
  for (let i = 0; i < text.length; i += 1) {
    const isMarked = marked.has(i);
    if (isMarked !== runMarked) {
      flush(i);
      runMarked = isMarked;
    }
    run += text[i];
  }
  flush(text.length);
  return <>{parts}</>;
}

async function choose(hit: Hit): Promise<void> {
  try {
    if ((hit.category === "class" || hit.category === "symbol") && hit.data.path) {
      const { line = 0, from = 0, to = 0 } = hit.data;
      await openFile(hit.data.path, { reveal: { line, from, to } });
    } else if (hit.category === "file" && hit.data.path) {
      await openFile(hit.data.path);
    } else if (hit.category === "action" && hit.data.id) {
      const client = await core();
      const { id } = hit.data;
      if (client) await runAction(id, () => client.request("actions/run", { id }));
    } else if (hit.category === "setting") {
      openSettings(hit.data.page ?? null);
    }
  } catch (reason) {
    toast({ title: errorText(reason), tone: "danger" });
  }
}

/** Search everywhere: files, actions and settings in one list. */
export function SearchPopup() {
  const { t } = useTranslation();
  const open = useSearch((state) => state.open);
  const opening = useSearch((state) => state.category);
  const [query, setQuery] = useState("");
  // Files and classes take the color of their file's mark (its state in version control).
  const marks = useDecorations((state) => state.index);
  const [category, setCategory] = useState<Category | null>(null);
  const [hits, setHits] = useState<Hit[]>([]);
  const [active, setActive] = useState(0);
  const [loading, setLoading] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLUListElement>(null);
  const mac = boot().os === "macos";

  useEffect(() => {
    if (open) {
      if (opening !== undefined) setCategory(opening);
      setActive(0);
      requestAnimationFrame(() => input.current?.select());
    }
  }, [open, opening]);

  // Each keystroke asks again; the answer to an older query is cancelled.
  useEffect(() => {
    if (!open) return;
    const abort = new AbortController();
    const timer = setTimeout(async () => {
      const client = await core();
      if (!client) return;
      setLoading(true);
      try {
        const found = await client.request<Hit[] | null>("search/query", { query, category, limit: 50 }, { signal: abort.signal });
        if (!abort.signal.aborted && found) {
          setHits(found);
          setActive(0);
        }
      } catch (reason) {
        if (!abort.signal.aborted) toast({ title: errorText(reason), tone: "danger" });
      } finally {
        if (!abort.signal.aborted) setLoading(false);
      }
    }, 60);
    return () => {
      clearTimeout(timer);
      abort.abort();
    };
  }, [open, query, category]);

  useEffect(() => {
    list.current?.querySelector(`[data-index="${active}"]`)?.scrollIntoView({ block: "nearest" });
  }, [active]);

  if (!open) return null;
  const close = () => useSearch.setState({ open: false, category: undefined });
  const run = (hit: Hit | undefined) => {
    if (!hit || !hit.enabled) return;
    close();
    void choose(hit);
  };

  return (
    <div className="fixed inset-0 z-modal flex justify-center bg-overlay pt-[12vh]" onPointerDown={(event) => event.target === event.currentTarget && close()}>
      <div
        role="dialog"
        aria-label={t("search.title")}
        className="flex h-fit max-h-[60vh] w-[640px] animate-pop-in flex-col overflow-hidden rounded-popover bg-elevated shadow-modal"
        onKeyDown={(event) => {
          if (event.key === "Escape") close();
          else if (event.key === "ArrowDown") setActive((i) => Math.min(hits.length - 1, i + 1));
          else if (event.key === "ArrowUp") setActive((i) => Math.max(0, i - 1));
          else if (event.key === "Enter") run(hits[active]);
          else if (event.key === "Tab") {
            const index = TABS.findIndex((tab) => tab.value === category);
            const next = TABS[(index + (event.shiftKey ? TABS.length - 1 : 1)) % TABS.length];
            setCategory(next?.value ?? null);
          } else return;
          event.preventDefault();
        }}
      >
        <div role="tablist" className="flex items-center gap-1 border-b border-border px-2 pt-2">
          {TABS.map((tab) => (
            <button
              key={tab.label}
              type="button"
              role="tab"
              aria-selected={tab.value === category}
              tabIndex={-1}
              onClick={() => {
                setCategory(tab.value);
                input.current?.focus();
              }}
              className={cn(
                "-mb-px cursor-default border-b-2 px-2 pb-1.5 text-[13px] outline-none",
                tab.value === category ? "border-primary text-fg" : "border-transparent text-fg-muted hover:text-fg",
              )}
            >
              {t(tab.label as never)}
            </button>
          ))}
          <span className="ml-auto pb-1.5 text-[11px] text-fg-subtle">{t("search.hint")}</span>
        </div>
        <div className="flex items-center gap-2 px-3">
          <Search size={15} className="shrink-0 text-fg-muted" />
          <input
            ref={input}
            aria-label={t("search.title")}
            placeholder={t("search.placeholder")}
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            className="h-10 flex-1 bg-transparent text-[14px] text-fg outline-none placeholder:text-fg-subtle"
          />
          {loading && <Spinner className="size-3.5" />}
        </div>
        <ul ref={list} role="listbox" aria-label={t("search.results")} className="min-h-0 flex-1 overflow-auto border-t border-border p-1">
          {hits.length === 0 && <li className="px-3 py-4 text-center text-[13px] text-fg-muted">{query.trim() ? t("search.nothing") : t("search.typeToSearch")}</li>}
          {hits.map((hit, index) => {
            const heading = category === null && hits[index - 1]?.category !== hit.category;
            return (
              <Fragment key={`${hit.category}-${hit.title}-${hit.detail}-${index}`}>
                {heading && <li className="px-2 pt-2 pb-1 text-[11px] font-medium text-fg-subtle uppercase">{t(`search.${hit.category}Group` as never)}</li>}
                <li
                  role="option"
                  data-index={index}
                  aria-selected={index === active}
                  aria-disabled={!hit.enabled || undefined}
                  onPointerMove={() => setActive(index)}
                  onClick={() => run(hit)}
                  className={cn(
                    "flex h-8 cursor-default items-center gap-2 rounded-control px-2 text-[13px]",
                    index === active ? "bg-primary-soft" : "",
                    hit.enabled ? "text-fg" : "text-fg-subtle",
                  )}
                >
                  <span className="shrink-0 text-fg-muted">{hit.category === "file" ? <ItemIcon name="file-text" file={hit.title} /> : ICONS[hit.category]}</span>
                  <span
                    className={cn(
                      "truncate",
                      hit.enabled && (hit.category === "file" || hit.category === "class") && hit.data.path
                        ? decorationClass(decorationOf(marks, hit.data.path))
                        : "",
                    )}
                  >
                    <Highlighted text={hit.title} positions={hit.positions} />
                  </span>
                  <span className="min-w-0 flex-1 truncate text-xs text-fg-subtle">{hit.detail}</span>
                  {hit.keybinding && <Kbd keys={keystrokes(hit.keybinding, mac)} />}
                </li>
              </Fragment>
            );
          })}
        </ul>
      </div>
    </div>
  );
}
