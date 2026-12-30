import type { HierarchyDirection, HierarchyItem, HierarchyKind, Target } from "@devforge/editor";
import { cn, Tabs } from "@devforge/ui";
import { ChevronDown, ChevronRight } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { create } from "zustand";

import { Loading } from "../chrome/Loading.tsx";
import { type Children, hierarchyRows, type HierarchyRow, parentKey, rowTarget } from "./hierarchyRows.ts";
import { OutlineIcon } from "./OutlineIcon.tsx";

type Ask = (direction: HierarchyDirection, item: HierarchyItem) => Promise<HierarchyItem[]>;

interface HierarchyState {
  kind: HierarchyKind | null;
  roots: HierarchyItem[];
  direction: HierarchyDirection;
  expanded: ReadonlySet<string>;
  children: Readonly<Record<string, Children>>;
  ask: Ask | null;
  open: ((target: Target) => void) | null;
}

const EMPTY: HierarchyState = {
  kind: null,
  roots: [],
  direction: "subtypes",
  expanded: new Set(),
  children: {},
  ask: null,
  open: null,
};

const useHierarchy = create<HierarchyState>()(() => EMPTY);

/** The directions of each hierarchy, the first shown first. */
const DIRECTIONS = {
  type: ["subtypes", "supertypes"],
  call: ["incoming", "outgoing"],
} as const satisfies Record<HierarchyKind, readonly HierarchyDirection[]>;

/**
 * Shows hierarchy `kind` whose top is `roots`, each top item open: `ask` gives what is under an
 * item, `open` shows a place.
 */
export function showHierarchy(kind: HierarchyKind, roots: HierarchyItem[], ask: Ask, open: (target: Target) => void): void {
  useHierarchy.setState({ ...EMPTY, kind, roots, ask, open });
  setDirection(DIRECTIONS[kind][0]);
}

/** Shows the other direction, its top items open again. */
function setDirection(direction: HierarchyDirection): void {
  const { roots } = useHierarchy.getState();
  useHierarchy.setState({ direction, expanded: new Set(), children: {} });
  roots.forEach((_, index) => expand(`${index}`));
}

/** The item at `key` in the tree as known. */
function itemAt(key: string): HierarchyItem | undefined {
  const { roots, children } = useHierarchy.getState();
  const parent = parentKey(key);
  const siblings = parent === null ? roots : children[parent];
  if (!Array.isArray(siblings)) return undefined;
  return siblings[Number(key.slice(key.lastIndexOf("/") + 1))];
}

/** Opens the node at `key`, asking what is under it the first time. */
function expand(key: string): void {
  const state = useHierarchy.getState();
  const item = itemAt(key);
  if (!item || !state.ask) return;
  useHierarchy.setState({ expanded: new Set([...state.expanded, key]) });
  const known = state.children[key];
  if (Array.isArray(known) || known === "loading") return;
  const direction = state.direction;
  useHierarchy.setState({ children: { ...state.children, [key]: "loading" } });
  const settle = (found: Children) => {
    const now = useHierarchy.getState();
    // An answer for a direction or a hierarchy no longer shown is dropped.
    if (now.direction !== direction || now.ask !== state.ask) return;
    useHierarchy.setState({ children: { ...now.children, [key]: found } });
  };
  state.ask(direction, item).then(settle, () => settle("failed"));
}

function collapse(key: string): void {
  const expanded = new Set(useHierarchy.getState().expanded);
  expanded.delete(key);
  useHierarchy.setState({ expanded });
}

const TITLES = { type: "hierarchy.type", call: "hierarchy.call" } as const;

/** The hierarchy popup: a tree whose nodes ask what is under them as they open. */
export function HierarchyView() {
  const { t } = useTranslation();
  const { kind, roots, direction, expanded, children, open } = useHierarchy();
  const [active, setActive] = useState(0);
  const list = useRef<HTMLUListElement>(null);
  const rows = hierarchyRows(roots, expanded, children);

  useEffect(() => {
    if (!kind) return;
    setActive(0);
    requestAnimationFrame(() => list.current?.focus());
  }, [kind, roots]);

  useEffect(() => {
    list.current?.querySelector(`[data-index="${active}"]`)?.scrollIntoView({ block: "nearest" });
  }, [active]);

  if (!kind) return null;
  const close = () => useHierarchy.setState(EMPTY);
  const go = (row: HierarchyRow | undefined) => {
    const target = row && rowTarget(row.item);
    if (!target) return;
    close();
    open?.(target);
  };
  const toggle = (row: HierarchyRow) => (row.state === "collapsed" ? expand(row.key) : collapse(row.key));
  const title = t(TITLES[kind], { name: roots[0]?.name ?? "" });

  return (
    <div className="fixed inset-0 z-modal flex justify-center bg-overlay pt-[12vh]" onPointerDown={(event) => event.target === event.currentTarget && close()}>
      <div
        role="dialog"
        aria-label={title}
        className="flex h-fit max-h-[60vh] w-[640px] max-w-[90vw] animate-pop-in flex-col overflow-hidden rounded-popover bg-elevated shadow-modal"
        onKeyDown={(event) => {
          const row = rows[active];
          if (event.key === "Escape") close();
          else if (event.key === "ArrowDown") setActive((i) => Math.min(rows.length - 1, i + 1));
          else if (event.key === "ArrowUp") setActive((i) => Math.max(0, i - 1));
          else if (event.key === "ArrowRight" && row) {
            if (row.state === "collapsed") expand(row.key);
            else if (row.state === "expanded") setActive((i) => Math.min(rows.length - 1, i + 1));
          } else if (event.key === "ArrowLeft" && row) {
            if (row.state === "expanded" || row.state === "loading" || row.state === "failed") collapse(row.key);
            else {
              const parent = parentKey(row.key);
              const at = rows.findIndex((r) => r.key === parent);
              if (at >= 0) setActive(at);
            }
          } else if (event.key === "Enter") go(row);
          else return;
          event.preventDefault();
        }}
      >
        <div className="flex h-9 shrink-0 items-center px-3 text-[13px] font-medium text-fg">{title}</div>
        <Tabs
          aria-label={title}
          value={direction}
          onValueChange={(value) => {
            setDirection(value);
            setActive(0);
            requestAnimationFrame(() => list.current?.focus());
          }}
          items={DIRECTIONS[kind].map((value) => ({ value, label: t(`hierarchy.direction.${value}`) }))}
        />
        <ul ref={list} tabIndex={0} role="tree" aria-label={title} className="min-h-0 flex-1 overflow-auto p-1 outline-none">
          {rows.map((row, index) => (
            <li
              key={row.key}
              role="treeitem"
              aria-level={row.depth + 1}
              aria-expanded={row.state === "leaf" ? undefined : row.state !== "collapsed"}
              aria-selected={index === active}
              data-index={index}
              onPointerMove={() => setActive(index)}
              onDoubleClick={() => go(row)}
              onClick={() => (rowTarget(row.item) && row.state === "leaf" ? go(row) : setActive(index))}
              style={{ paddingLeft: `${4 + row.depth * 16}px` }}
              className={cn("flex h-7 cursor-default items-center gap-1.5 rounded-control pr-2 text-[13px] text-fg", index === active && "bg-primary-soft")}
            >
              <span
                className="flex w-4 shrink-0 justify-center text-fg-muted"
                onClick={(event) => {
                  event.stopPropagation();
                  setActive(index);
                  if (row.state !== "leaf") toggle(row);
                }}
              >
                {row.state === "leaf" ? null : row.state === "collapsed" ? <ChevronRight size={13} aria-hidden="true" /> : <ChevronDown size={13} aria-hidden="true" />}
              </span>
              <span className="shrink-0 text-fg-muted">
                <OutlineIcon kind={row.item.kind} />
              </span>
              <span className={cn("truncate", !row.item.target && "text-fg-muted")}>{row.item.name}</span>
              {row.item.detail && <span className="min-w-0 flex-1 truncate text-xs text-fg-subtle">{row.item.detail}</span>}
              {(row.item.calls?.length ?? 0) > 1 && (
                <span className="shrink-0 text-xs text-fg-subtle">{t("hierarchy.calls", { count: row.item.calls?.length ?? 0 })}</span>
              )}
              {row.state === "loading" && <Loading className="shrink-0">{t("hierarchy.loading")}</Loading>}
              {row.state === "failed" && <span className="shrink-0 text-xs text-danger">{t("hierarchy.failed")}</span>}
            </li>
          ))}
        </ul>
      </div>
    </div>
  );
}
