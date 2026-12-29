import { Button, Empty, Spinner, cn } from "@devforge/ui";
import { useVirtualizer } from "@tanstack/react-virtual";
import { ChevronDown, ChevronRight, CircleAlert } from "lucide-react";

import { ItemIcon } from "./icons.tsx";
import { isWithin, onReveal, showTree, type FileTree } from "./reveal.ts";
import { openMatches } from "./searchTree.ts";
import { NOTHING, pressed, range, toggled, type Selection } from "./selection.ts";
import { keptTree } from "./treeState.ts";
import { useCallback, useEffect, useLayoutEffect, useMemo, useReducer, useRef, useState, type KeyboardEvent, type MouseEvent, type ReactNode } from "react";

import { field, type ColumnSpec, type Invoke, type Item, type ItemTemplate, type ViewHost } from "./types.ts";

const mac = /Mac/.test(navigator.platform);

/** Items fetched per request. */
const PAGE = 200;
const ROW_HEIGHT = 26;

interface Loaded {
  items: Item[];
  /** The query the items were found for; `null` before any came. */
  query: string | null;
  total: number;
  loading: boolean;
  error: unknown;
}

/** The items of collection `node` (under `parent`) matching `query`, loaded page by page. */
function usePages(host: ViewHost, node: string, parent: string | null, query: string, refresh: number) {
  const [state, setState] = useState<Loaded>({ items: [], query: null, total: 0, loading: true, error: null });
  const generation = useRef(0);

  const load = useCallback(
    async (offset: number) => {
      const current = ++generation.current;
      setState((s) => ({ ...s, loading: true, error: null }));
      try {
        const page = await host.page(node, parent, query, offset, PAGE);
        if (current !== generation.current) return;
        setState((s) => ({
          items: offset === 0 ? page.items : [...s.items, ...page.items],
          query,
          total: page.total,
          loading: false,
          error: null,
        }));
      } catch (error) {
        if (current === generation.current) setState((s) => ({ ...s, loading: false, error }));
      }
    },
    [host, node, parent, query],
  );

  useEffect(() => {
    void load(0);
  }, [load, refresh]);

  const more = useCallback(() => {
    if (!state.loading && state.items.length < state.total) void load(state.items.length);
  }, [load, state]);

  return { ...state, more, reload: () => void load(0) };
}

function Failure({ host, error, retry }: { host: ViewHost; error: unknown; retry: () => void }) {
  return (
    <Empty
      className="flex-1"
      icon={<CircleAlert size={24} strokeWidth={1.5} />}
      title={host.hostText.failed(error)}
      action={
        <Button size="sm" onClick={retry}>
          {host.hostText.retry}
        </Button>
      }
    />
  );
}

function Loading({ host }: { host: ViewHost }) {
  return (
    <div className="flex flex-1 items-center justify-center gap-2 p-4 text-xs text-fg-muted">
      <Spinner className="size-3.5" /> {host.hostText.loading}
    </div>
  );
}

/** Up/down/home/end move the active row; Enter activates it. */
function useRows(count: number, activate: (index: number) => void) {
  const [active, setActive] = useState(0);
  useEffect(() => {
    if (active >= count) setActive(Math.max(0, count - 1));
  }, [active, count]);
  const onKeyDown = (event: KeyboardEvent, extra?: (key: string, index: number) => boolean) => {
    if (count === 0) return;
    let next = active;
    if (event.key === "ArrowDown") next = Math.min(count - 1, active + 1);
    else if (event.key === "ArrowUp") next = Math.max(0, active - 1);
    else if (event.key === "Home") next = 0;
    else if (event.key === "End") next = count - 1;
    else if (event.key === "Enter") activate(active);
    else if (!extra?.(event.key, active)) return;
    event.preventDefault();
    setActive(next);
  };
  return { active, setActive, onKeyDown };
}

interface VirtualRowsProps {
  count: number;
  label: string;
  role: "listbox" | "tree" | "grid";
  active: number;
  onKeyDown: (event: KeyboardEvent) => void;
  onEnd: () => void;
  header?: ReactNode;
  /** Rows as wide as what they say, scrolled sideways, instead of as wide as the view. */
  wide?: boolean;
  /** Several rows can be selected. */
  multiple?: boolean;
  row: (index: number) => ReactNode;
}

function VirtualRows({ count, label, role, active, onKeyDown, onEnd, header, wide = false, multiple = false, row }: VirtualRowsProps) {
  const scroller = useRef<HTMLDivElement>(null);
  const content = useRef<HTMLDivElement>(null);
  // Only the rows in view are there: the widest seen so far keeps the width steady.
  const [widest, setWidest] = useState(0);
  const virtualizer = useVirtualizer({
    count,
    getScrollElement: () => scroller.current,
    estimateSize: () => ROW_HEIGHT,
    overscan: 12,
  });
  const items = virtualizer.getVirtualItems();
  const last = items[items.length - 1];
  useEffect(() => {
    if (last && last.index >= count - 1) onEnd();
  }, [last, count, onEnd]);
  useEffect(() => {
    virtualizer.scrollToIndex(active, { align: "auto" });
  }, [active, virtualizer]);
  // Folders opened or closed: what was the widest may be gone.
  useLayoutEffect(() => setWidest(0), [count]);
  // Rows are at least as wide as the view, so in a narrower one they are measured anew.
  useEffect(() => {
    const view = scroller.current;
    if (!wide || !view) return undefined;
    let width = view.clientWidth;
    const observer = new ResizeObserver(() => {
      if (view.clientWidth === width) return;
      width = view.clientWidth;
      setWidest(0);
    });
    observer.observe(view);
    return () => observer.disconnect();
  }, [wide]);
  useLayoutEffect(() => {
    if (!wide) return;
    const rows = [...(content.current?.children ?? [])] as HTMLElement[];
    const width = Math.max(0, ...rows.map((one) => one.offsetWidth));
    if (width > widest) setWidest(width);
  });
  return (
    <div
      ref={scroller}
      role={role}
      aria-label={label}
      aria-multiselectable={multiple || undefined}
      tabIndex={0}
      onKeyDown={onKeyDown}
      className="min-h-0 flex-1 overflow-auto outline-none [scrollbar-gutter:stable] focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset"
    >
      {header}
      <div ref={content} className="relative min-w-full" style={{ height: virtualizer.getTotalSize(), width: wide && widest ? widest : undefined }}>
        {items.map((item) => (
          <div
            key={item.key}
            className={wide ? "absolute left-0 w-max min-w-full" : "absolute inset-x-0"}
            style={{ top: item.start, height: ROW_HEIGHT }}
          >
            {row(item.index)}
          </div>
        ))}
      </div>
    </div>
  );
}

const rowClass = (active: boolean) =>
  cn(
    "flex h-full cursor-default items-center gap-2 px-2 text-[13px] text-fg",
    active ? "bg-primary-soft" : "hover:bg-hover",
  );

interface CollectionProps {
  host: ViewHost;
  id: string;
  query: string;
  /** Changes when the data changed and the collection loads again. */
  refresh: number;
  onSelect?: Invoke | null | undefined;
  onActivate?: Invoke | null | undefined;
  /** The menu group of its items' context menu. */
  contextMenu?: string | null | undefined;
  empty?: string | null | undefined;
}

/** A right click on an item: selects it and opens the collection's context menu for it. */
function contextHandler(
  host: ViewHost,
  menu: string | null | undefined,
  item: Item,
  select: () => Item[],
): ((event: MouseEvent<HTMLElement>) => void) | undefined {
  if (!menu || !host.contextMenu) return undefined;
  return (event) => {
    event.preventDefault();
    const items = select();
    const box = event.currentTarget.getBoundingClientRect();
    // From the keyboard there is no pointer: open by the item.
    const at = event.clientX !== 0 || event.clientY !== 0 ? { x: event.clientX, y: event.clientY } : { x: box.left + 16, y: box.bottom };
    host.contextMenu?.(menu, item, at, items);
  };
}

/** The name of the file or folder `item` is, if its icon says that it is one. */
function fileOf(item: Item, icon: string): string | undefined {
  const { path } = item;
  if (typeof path !== "string" || !/^(file|folder)/.test(icon)) return undefined;
  return path.split(/[\\/]/).pop() || undefined;
}

function emptyText(host: ViewHost, empty: string | null | undefined): string {
  return empty ? host.text(empty) : "";
}

export function ListView({ host, id, query, refresh, item, onSelect, onActivate, contextMenu, empty }: CollectionProps & { item: ItemTemplate }) {
  const data = usePages(host, id, null, query, refresh);
  const activate = (index: number) => {
    const target = data.items[index];
    if (target && onActivate) host.invoke(onActivate.command, target);
  };
  const rows = useRows(data.items.length, activate);
  if (data.error && data.items.length === 0) return <Failure host={host} error={data.error} retry={data.reload} />;
  if (data.loading && data.items.length === 0) return <Loading host={host} />;
  if (data.items.length === 0) return <Empty className="flex-1" title={emptyText(host, empty)} />;
  return (
    <VirtualRows
      count={data.items.length}
      label={id}
      role="listbox"
      active={rows.active}
      onKeyDown={(e) => rows.onKeyDown(e)}
      onEnd={data.more}
      row={(index) => {
        const entry = data.items[index] as Item;
        return (
          <div
            role="option"
            aria-selected={index === rows.active}
            className={rowClass(index === rows.active)}
            onClick={() => {
              rows.setActive(index);
              if (onSelect) host.invoke(onSelect.command, entry);
            }}
            onDoubleClick={() => activate(index)}
            onContextMenu={contextHandler(host, contextMenu, entry, () => {
              rows.setActive(index);
              return [entry];
            })}
          >
            {item.icon && <ItemIcon name={field(entry, item.icon)} file={fileOf(entry, field(entry, item.icon))} />}
            <span className="truncate">{field(entry, item.text)}</span>
            {item.description && <span className="truncate text-xs text-fg-muted">{field(entry, item.description)}</span>}
          </div>
        );
      }}
    />
  );
}

export function TableView({ host, id, query, refresh, columns, onSelect, onActivate, contextMenu, empty }: CollectionProps & { columns: ColumnSpec[] }) {
  const data = usePages(host, id, null, query, refresh);
  const activate = (index: number) => {
    const target = data.items[index];
    if (target && onActivate) host.invoke(onActivate.command, target);
  };
  const rows = useRows(data.items.length, activate);
  const template = columns.map((c) => (c.width ? `${c.width}fr` : "1fr")).join(" ");
  if (data.error && data.items.length === 0) return <Failure host={host} error={data.error} retry={data.reload} />;
  if (data.loading && data.items.length === 0) return <Loading host={host} />;
  if (data.items.length === 0) return <Empty className="flex-1" title={emptyText(host, empty)} />;
  return (
    <VirtualRows
      count={data.items.length}
      label={id}
      role="grid"
      active={rows.active}
      onKeyDown={(e) => rows.onKeyDown(e)}
      onEnd={data.more}
      header={
        <div
          role="row"
          className="sticky top-0 z-10 grid h-7 items-center border-b border-border bg-surface-2 px-2 text-xs font-medium text-fg-muted"
          style={{ gridTemplateColumns: template }}
        >
          {columns.map((column) => (
            <span key={column.field} role="columnheader" className="truncate pr-2">
              {host.text(column.title)}
            </span>
          ))}
        </div>
      }
      row={(index) => {
        const entry = data.items[index] as Item;
        return (
          <div
            role="row"
            aria-selected={index === rows.active}
            className={cn(rowClass(index === rows.active), "grid gap-0")}
            style={{ gridTemplateColumns: template }}
            onClick={() => {
              rows.setActive(index);
              if (onSelect) host.invoke(onSelect.command, entry);
            }}
            onDoubleClick={() => activate(index)}
            onContextMenu={contextHandler(host, contextMenu, entry, () => {
              rows.setActive(index);
              return [entry];
            })}
          >
            {columns.map((column) => (
              <span key={column.field} role="gridcell" className="truncate pr-2">
                {field(entry, column.field)}
              </span>
            ))}
          </div>
        );
      }}
    />
  );
}

interface TreeRow {
  item: Item;
  depth: number;
  key: string;
}

export function TreeView({
  host,
  id,
  query,
  refresh,
  item,
  onSelect,
  onActivate,
  onDrop,
  multiple = false,
  keys = {},
  contextMenu,
  reveal,
  empty,
}: CollectionProps & { item: ItemTemplate; onDrop?: Invoke | null | undefined; multiple?: boolean | undefined; keys?: Record<string, Invoke> | undefined; reveal?: string | null | undefined }) {
  const top = usePages(host, id, null, query, refresh);
  const [expanded, setExpanded] = useState<ReadonlySet<string>>(new Set());
  const [children, setChildren] = useState<ReadonlyMap<string, Item[]>>(new Map());

  // What was kept for the project is put back (with no search) before anything is kept again:
  // `restored` is the query it was put back for.
  const restored = useRef<string | null>(null);

  // A new search starts collapsed with nothing cached.
  useEffect(() => {
    restored.current = null;
    setExpanded(new Set());
    setChildren(new Map());
  }, [query]);

  // Changed data: load the open folders again, keeping them open; gone ones close.
  const expandedRef = useRef(expanded);
  expandedRef.current = expanded;
  useEffect(() => {
    if (refresh === 0) return;
    let live = true;
    const open = [...expandedRef.current];
    void Promise.all(
      open.map((key) =>
        host.page(id, key, query, 0, 500).then(
          (page) => [key, page.items] as const,
          () => null,
        ),
      ),
    ).then((loaded) => {
      if (!live) return;
      const next = new Map<string, Item[]>();
      for (const entry of loaded) if (entry) next.set(entry[0], entry[1]);
      setChildren(next);
      setExpanded(new Set(open.filter((key) => next.has(key))));
    });
    return () => {
      live = false;
    };
  }, [refresh, host, id, query]);

  const keyOf = (entry: Item) => String(entry.id ?? field(entry, item.text));

  // Dragging items onto a `droppable` one runs `onDrop`.
  const dragged = useRef<Item[]>([]);
  const [dropOn, setDropOn] = useState<string | null>(null);
  const dragging = Boolean(onDrop && host.drop);
  const dropsHere = (row: TreeRow) => Boolean(row.item.droppable) && dragged.current.length > 0 && !dragged.current.some((entry) => keyOf(entry) === row.key);

  // Revealing a file: open the folders down to it, then select it once its row is there.
  const loaded = useRef({ top: top.items, children, query });
  loaded.current = { top: top.items, children, query };
  const [selectKey, setSelectKey] = useState<string | null>(null);
  // Registered again once the first page is in, so a request made before is answered.
  const ready = top.items.length > 0;
  useEffect(() => {
    if (!reveal || !ready) return undefined;
    return onReveal(async (target) => {
      const { top: items, children: known, query: asked } = loaded.current;
      const fetched = new Map(known);
      const opened: string[] = [];
      let level = items;
      for (;;) {
        const entry = level.find((e) => {
          const path = field(e, reveal);
          return path === target || isWithin(target, path);
        });
        if (!entry) return false;
        const key = keyOf(entry);
        if (field(entry, reveal) === target) {
          setChildren(fetched);
          setExpanded((s) => new Set([...s, ...opened]));
          setSelectKey(key);
          return true;
        }
        let kids = fetched.get(key);
        if (!kids) {
          try {
            kids = (await host.page(id, key, asked, 0, 500)).items;
          } catch {
            return false;
          }
          fetched.set(key, kids);
        }
        opened.push(key);
        level = kids;
      }
    });
  }, [reveal, ready, host, id, item.text]);

  // The folders open when the project was last left, loaded again; those gone stay closed.
  useEffect(() => {
    if (!ready || query !== "" || restored.current === "") return undefined;
    if (!host.state) {
      restored.current = "";
      return undefined;
    }
    let live = true;
    void host
      .state(id)
      .catch(() => null)
      .then(async (kept) => {
        if (!live) return;
        const { expanded: open, selected } = keptTree(kept);
        const loaded = await Promise.all(
          open.map((key) =>
            host.page(id, key, "", 0, 500).then(
              (page) => [key, page.items] as const,
              () => null,
            ),
          ),
        );
        if (!live) return;
        const next = new Map<string, Item[]>();
        for (const entry of loaded) if (entry) next.set(entry[0], entry[1]);
        setChildren((known) => new Map([...known, ...next]));
        setExpanded((now) => new Set([...now, ...next.keys()]));
        if (selected) setSelectKey(selected);
        restored.current = "";
      });
    return () => {
      live = false;
    };
  }, [ready, query, host, id]);

  // A search opens the folders its matches are in, once: what the user closes then stays
  // closed. After a moment, as each letter typed is a search of its own.
  const searched = useRef("");
  useEffect(() => {
    if (query.trim() === "") {
      searched.current = "";
      return undefined;
    }
    if (top.query !== query || searched.current === query) return undefined;
    let live = true;
    const timer = setTimeout(() => {
      const load = async (key: string) => (await host.page(id, key, query, 0, 500)).items;
      void openMatches(top.items, keyOf, load, () => live).then((opened) => {
        if (!live) return;
        searched.current = query;
        setChildren((known) => new Map([...known, ...opened]));
        setExpanded((now) => new Set([...now, ...opened.keys()]));
      });
    }, 150);
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [top.items, top.query, query, host, id, item.text]);

  const toggle = async (entry: Item, open: boolean) => {
    const key = keyOf(entry);
    if (!open) {
      setExpanded((s) => new Set([...s].filter((k) => k !== key)));
      return;
    }
    if (!children.has(key)) {
      try {
        const page = await host.page(id, key, query, 0, 500);
        setChildren((m) => new Map(m).set(key, page.items));
      } catch {
        return;
      }
    }
    setExpanded((s) => new Set(s).add(key));
  };

  // Names of files follow the marks put on them.
  const [, remark] = useReducer((n: number) => n + 1, 0);
  useEffect(() => (reveal ? host.onFileMarks?.(remark) : undefined), [host, reveal]);

  const rows = useMemo(() => {
    const out: TreeRow[] = [];
    const visit = (items: Item[], depth: number) => {
      for (const entry of items) {
        const key = keyOf(entry);
        out.push({ item: entry, depth, key });
        const kids = children.get(key);
        if (expanded.has(key) && kids) visit(kids, depth + 1);
      }
    };
    visit(top.items, 0);
    return out;
  }, [top.items, children, expanded, item.text]);

  // The title bar of a window with the project's files opens and closes its folders.
  const treeNow = useRef<FileTree | null>(null);
  useEffect(() => {
    if (!reveal) return undefined;
    return showTree({
      expand: () => treeNow.current?.expand(),
      collapse: () => treeNow.current?.collapse(),
      selected: () => treeNow.current?.selected() ?? null,
    });
  }, [reveal]);

  const activate = (index: number) => {
    const row = rows[index];
    if (!row) return;
    // Rows with children open and close; leaves run the activate command.
    if (row.item.hasChildren) void toggle(row.item, !expanded.has(row.key));
    else if (onActivate) host.invoke(onActivate.command, row.item);
  };
  const nav = useRows(rows.length, activate);

  // Several rows selected: the one with the focus and the others.
  const [selection, setSelection] = useState<Selection>(NOTHING);
  const isSelected = (index: number) => index === nav.active || selection.others.has(rows[index]?.key ?? "");
  const selectedItems = () => rows.filter((_, index) => isSelected(index)).map((row) => row.item);
  const names = () => rows.map((row) => row.key);
  treeNow.current = {
    selected: () => rows[nav.active]?.item ?? null,
    collapse: () => {
      // The selection goes to the folder of the first level it is in.
      const row = rows.slice(0, nav.active + 1).reverse().find((one) => one.depth === 0);
      setExpanded(new Set());
      if (row) setSelectKey(row.key);
    },
    expand: () => {
      const row = rows[nav.active];
      const load = async (key: string) => (await host.page(id, key, query, 0, 500)).items;
      const [from, limit] = row?.item.hasChildren ? [[row.item], undefined] : [top.items, top.items.filter((one) => one.hasChildren).length];
      void openMatches(from, keyOf, load, () => true, limit).then((opened) => {
        setChildren((known) => new Map([...known, ...opened]));
        setExpanded((now) => new Set([...now, ...opened.keys()]));
      });
    },
  };
  const extend = (to: number) => {
    const anchor = selection.anchor ?? rows[nav.active]?.key ?? null;
    setSelection({ others: range(names(), anchor, to), anchor });
    nav.setActive(to);
  };
  /** Selects the row at `index` alone unless it is one of those selected; the items selected then. */
  const take = (index: number): Item[] => {
    if (isSelected(index)) {
      const items = selectedItems();
      // The row left is still selected when the focus goes to another.
      if (items.length > 1) setSelection((s) => ({ ...s, others: new Set([...s.others, rows[nav.active]?.key ?? ""]) }));
      nav.setActive(index);
      return items;
    }
    setSelection(NOTHING);
    nav.setActive(index);
    const row = rows[index];
    return row ? [row.item] : [];
  };
  /** Keys that select several rows or run a command for them; whether `event` was one. */
  const onSelectionKey = (event: KeyboardEvent): boolean => {
    const row = rows[nav.active];
    if (!row) return false;
    const invoke = host.invokeAll ? pressed(keys, event, mac) : undefined;
    if (invoke) {
      if (!event.repeat) host.invokeAll?.(invoke.command, row.item, selectedItems());
      return true;
    }
    if (!multiple) return false;
    if (event.shiftKey && (event.key === "ArrowDown" || event.key === "ArrowUp")) {
      extend(Math.max(0, Math.min(rows.length - 1, nav.active + (event.key === "ArrowDown" ? 1 : -1))));
      return true;
    }
    if (event.key.toLowerCase() === "a" && !event.shiftKey && !event.altKey && (mac ? event.metaKey : event.ctrlKey)) {
      setSelection({ others: new Set(names()), anchor: row.key });
      return true;
    }
    if (event.key === "Escape" && selection.others.size > 0) {
      setSelection(NOTHING);
      return true;
    }
    if (["ArrowDown", "ArrowUp", "Home", "End"].includes(event.key)) setSelection(NOTHING);
    return false;
  };

  useEffect(() => {
    if (selectKey === null) return;
    const index = rows.findIndex((row) => row.key === selectKey);
    if (index >= 0) {
      setSelection(NOTHING);
      nav.setActive(index);
      setSelectKey(null);
    }
  }, [selectKey, rows, nav]);

  // The open folders and the selected item are kept a moment after they change, and when the
  // view goes; never while a search shows, nor before what was kept is back.
  const selected = rows[nav.active]?.key ?? null;
  const pending = useRef<{ expanded: string[]; selected: string | null } | null>(null);
  useEffect(() => {
    if (!host.saveState || query !== "" || restored.current !== "" || !ready) return undefined;
    pending.current = { expanded: [...expanded], selected };
    const timer = setTimeout(() => {
      if (pending.current) host.saveState?.(id, pending.current);
      pending.current = null;
    }, 400);
    return () => clearTimeout(timer);
  }, [expanded, selected, query, ready, host, id]);
  useEffect(
    () => () => {
      if (pending.current) host.saveState?.(id, pending.current);
      pending.current = null;
    },
    [host, id],
  );

  if (top.error && top.items.length === 0) return <Failure host={host} error={top.error} retry={top.reload} />;
  if (top.loading && top.items.length === 0) return <Loading host={host} />;
  if (rows.length === 0) return <Empty className="flex-1" title={emptyText(host, empty)} />;
  return (
    <VirtualRows
      count={rows.length}
      label={id}
      role="tree"
      wide
      active={nav.active}
      onEnd={top.more}
      multiple={multiple}
      onKeyDown={(event) => {
        if (onSelectionKey(event)) {
          event.preventDefault();
          return;
        }
        nav.onKeyDown(event, (key, index) => {
          const row = rows[index];
          if (!row?.item.hasChildren) return false;
          const open = expanded.has(row.key);
          if (key === "ArrowRight" && !open) void toggle(row.item, true);
          else if (key === "ArrowLeft" && open) void toggle(row.item, false);
          else return false;
          return true;
        });
      }}
      row={(index) => {
        const row = rows[index] as TreeRow;
        const open = expanded.has(row.key);
        const parent = Boolean(row.item.hasChildren);
        const [size, modified] = [item.size && row.item[item.size], item.modified && row.item[item.modified]];
        const details = typeof size === "number" || typeof modified === "number" ? host.fileDetails?.(typeof size === "number" ? size : null, typeof modified === "number" ? modified : null) : "";
        return (
          <div
            role="treeitem"
            aria-level={row.depth + 1}
            aria-expanded={parent ? open : undefined}
            aria-selected={isSelected(index)}
            className={cn(rowClass(isSelected(index)), dropOn === row.key && "ring-1 ring-inset ring-ring")}
            style={{ paddingLeft: 8 + row.depth * 16 }}
            onClick={(event) => {
              // On a Mac, Control with a click is a right click.
              if (multiple && (mac ? event.metaKey : event.ctrlKey)) {
                const next = toggled(names(), selection, nav.active, index);
                setSelection({ others: next.others, anchor: row.key });
                nav.setActive(next.active);
                return;
              }
              if (multiple && event.shiftKey) {
                extend(index);
                return;
              }
              setSelection(NOTHING);
              nav.setActive(index);
              if (onSelect) host.invoke(onSelect.command, row.item);
            }}
            onDoubleClick={() => activate(index)}
            onContextMenu={contextHandler(host, contextMenu, row.item, () => take(index))}
            draggable={dragging || undefined}
            onDragStart={(event) => {
              if (!dragging) return;
              // A row that is not one of those selected goes alone.
              dragged.current = isSelected(index) ? selectedItems() : [row.item];
              event.dataTransfer.effectAllowed = "copyMove";
              const path = reveal ? field(row.item, reveal) : "";
              // Where it is, for what takes files; as text, its name says too little.
              if (path) event.dataTransfer.setData("application/x-devforge-path", path);
              event.dataTransfer.setData("text/plain", path || field(row.item, item.text));
            }}
            onDragEnd={() => {
              dragged.current = [];
              setDropOn(null);
            }}
            onDragOver={(event) => {
              if (!dragging || !dropsHere(row)) return;
              event.preventDefault();
              event.dataTransfer.dropEffect = "move";
              if (dropOn !== row.key) setDropOn(row.key);
            }}
            onDragLeave={() => {
              if (dropOn === row.key) setDropOn(null);
            }}
            onDrop={(event) => {
              const sources = dragged.current;
              const here = dropsHere(row);
              setDropOn(null);
              dragged.current = [];
              if (!onDrop || !here) return;
              event.preventDefault();
              host.drop?.(onDrop.command, sources, row.item);
            }}
          >
            <span
              aria-label={parent ? (open ? host.hostText.collapse : host.hostText.expand) : undefined}
              className="flex size-4 shrink-0 items-center justify-center text-fg-muted"
              onClick={(event) => {
                if (!parent) return;
                event.stopPropagation();
                void toggle(row.item, !open);
              }}
            >
              {parent && (open ? <ChevronDown size={14} /> : <ChevronRight size={14} />)}
            </span>
            {item.icon && <ItemIcon name={field(row.item, item.icon)} file={fileOf(row.item, field(row.item, item.icon))} open={open} />}
            <span className={cn("shrink-0 whitespace-nowrap", reveal && host.fileClass?.(field(row.item, reveal)))}>{field(row.item, item.text)}</span>
            {item.description && <span className="shrink-0 text-xs whitespace-nowrap text-fg-muted">{field(row.item, item.description)}</span>}
            {details && <span className="shrink-0 pl-1 text-xs whitespace-nowrap text-fg-muted">{details}</span>}
          </div>
        );
      }}
    />
  );
}

