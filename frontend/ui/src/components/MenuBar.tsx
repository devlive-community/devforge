import {
  FloatingPortal,
  autoUpdate,
  flip,
  offset,
  shift,
  useFloating,
  type Placement,
  type VirtualElement,
} from "@floating-ui/react";
import { Check, ChevronDown, ChevronRight, Search } from "lucide-react";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type ReactNode } from "react";

import { cn } from "../cn.ts";
import { popupItem, popupMuted, popupPanel, popupSeparator } from "../popup.ts";
import { matching } from "./menuSearch.ts";

export type MenuEntry =
  | {
      kind: "item";
      id: string;
      label: string;
      /** Shown on the right, e.g. `Ctrl+O`. */
      shortcut?: string | undefined;
      disabled?: boolean | undefined;
      /** Whether it is on, for one that is turned on and off or chosen among others. */
      checked?: boolean | undefined;
      icon?: ReactNode;
      onSelect(): void;
    }
  | { kind: "submenu"; id: string; label: string; icon?: ReactNode; children: MenuEntry[] }
  | { kind: "separator" };

export interface TopMenu {
  id: string;
  label: string;
  children: MenuEntry[];
}

export interface MenuBarProps {
  menus: TopMenu[];
  /** Names the bar for screen readers. */
  label: string;
  className?: string | undefined;
}

/** Marks every element belonging to an open menu, so outside clicks can be told apart. */
const MENU_ATTRIBUTE = "data-df-menu";

const itemClass = cn(popupItem, "gap-6 pr-1.5");

function focusable(menu: HTMLElement | null): HTMLElement[] {
  if (!menu) return [];
  return [...menu.querySelectorAll<HTMLElement>(":scope > [data-menu-item]:not([aria-disabled=true])")];
}

/** Moves focus within a menu: `1` down, `-1` up, wrapping around. */
function moveFocus(menu: HTMLElement | null, step: 1 | -1) {
  const items = focusable(menu);
  if (items.length === 0) return;
  const current = items.indexOf(document.activeElement as HTMLElement);
  const next = current < 0 ? (step === 1 ? 0 : items.length - 1) : (current + step + items.length) % items.length;
  items[next]?.focus();
}

/** What stands before the names of a list: a mark for what is on, and a picture. */
function Lead({ marks, icons, checked, icon }: { marks: boolean; icons: boolean; checked?: boolean | undefined; icon?: ReactNode }) {
  if (!marks && !icons) return null;
  return (
    <span className="-mr-4 flex shrink-0 items-center gap-1.5">
      {marks && <span className="flex size-3.5 items-center justify-center">{checked && <Check size={13} />}</span>}
      {icons && <span className="flex size-4 items-center justify-center">{icon}</span>}
    </span>
  );
}

interface ListProps {
  entries: MenuEntry[];
  /** What it opens from: a menu button, a submenu item, or a point (a context menu). */
  anchor: HTMLElement | VirtualElement | null;
  placement: Placement;
  /** Close everything. */
  onClose(): void;
  /** Close everything, give focus back to where it was, then run the item. */
  onChoose(select: () => void): void;
  /** ArrowLeft at the top level: previous menu; in a submenu: back to the parent. */
  onLeft(): void;
  /** ArrowRight on a plain item: next top menu. */
  onRight(): void;
  /** Focus the first item once shown (keyboard opening). */
  autoFocus: boolean;
  /** Without `autoFocus`, still take the keys once shown, no item chosen yet. */
  takeKeys?: boolean;
  /** A field above the items finds some by their names, those of submenus too. */
  search?: MenuSearch | undefined;
}

export interface MenuSearch {
  /** Names the field and stands in it while it is empty. */
  label: string;
  /** Shown when no item has such a name. */
  nothing: string;
}

function MenuList({ entries: all, anchor, placement, onClose, onChoose, onLeft, onRight, autoFocus, takeKeys = false, search }: ListProps) {
  const [query, setQuery] = useState("");
  const field = useRef<HTMLInputElement | null>(null);
  const entries = useMemo(() => matching(all, query), [all, query]);
  // Names line up when some have a mark or a picture before them.
  const marks = entries.some((entry) => entry.kind === "item" && entry.checked !== undefined);
  const icons = entries.some((entry) => entry.kind !== "separator" && entry.icon);
  // One opened at a point may cover it, so a tall one stays whole when neither side has room.
  const atPoint = !(anchor instanceof HTMLElement);
  const { refs, floatingStyles } = useFloating({
    placement,
    strategy: "fixed",
    whileElementsMounted: autoUpdate,
    middleware: [offset(placement.startsWith("right") ? 4 : 2), flip(), shift({ padding: 6, crossAxis: atPoint })],
  });
  // A point (a context menu) only positions it; an element also scrolls and resizes with it.
  useLayoutEffect(() => {
    if (anchor instanceof HTMLElement) refs.setReference(anchor);
    else refs.setPositionReference(anchor);
  }, [anchor, refs]);
  const list = useRef<HTMLDivElement | null>(null);
  // The portal puts the list in the page after the first render, so focus waits for it.
  const [shown, setShown] = useState(false);
  // Whether some items are below what is seen, as on a low window.
  const [more, setMore] = useState(false);
  const look = useCallback(() => {
    const at = list.current;
    setMore(at !== null && at.scrollHeight - at.scrollTop - at.clientHeight > 4);
  }, []);
  useEffect(() => {
    if (!shown) return;
    look();
    window.addEventListener("resize", look);
    return () => window.removeEventListener("resize", look);
  }, [shown, entries, look]);
  const [openSub, setOpenSub] = useState<{ id: string; element: HTMLElement; keyboard: boolean } | null>(null);

  useEffect(() => {
    if (!shown) return;
    if (field.current) field.current.focus({ preventScroll: true });
    else if (autoFocus) focusable(list.current)[0]?.focus();
    else if (takeKeys) list.current?.focus({ preventScroll: true });
  }, [shown, autoFocus, takeKeys]);

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.target === field.current) {
      if (event.nativeEvent.isComposing) return;
      if (event.key === "ArrowDown") moveFocus(list.current, 1);
      else if (event.key === "ArrowUp") moveFocus(list.current, -1);
      else if (event.key === "Enter") focusable(list.current)[0]?.click();
      else if (event.key === "Escape") onClose();
      else return;
      event.preventDefault();
      event.stopPropagation();
      return;
    }
    // Letters typed on an item go on searching.
    if (field.current && event.key.length === 1 && event.key !== " " && !event.metaKey && !event.ctrlKey && !event.altKey) {
      field.current.focus();
      return;
    }
    // Keys belong to the innermost open list only.
    if (event.target instanceof HTMLElement && event.target !== list.current && event.target.parentElement !== list.current) return;
    switch (event.key) {
      case "ArrowDown":
        moveFocus(list.current, 1);
        break;
      case "ArrowUp":
        moveFocus(list.current, -1);
        break;
      case "ArrowLeft":
        onLeft();
        break;
      case "ArrowRight": {
        const target = event.target as HTMLElement;
        const id = target.dataset.submenu;
        if (id) setOpenSub({ id, element: target, keyboard: true });
        else onRight();
        break;
      }
      case "Escape":
        onClose();
        break;
      default:
        return;
    }
    event.preventDefault();
    event.stopPropagation();
  };

  const setList = useCallback(
    (element: HTMLDivElement | null) => {
      list.current = element;
      refs.setFloating(element);
      setShown(element !== null);
    },
    [refs],
  );

  return (
    <FloatingPortal>
      <div
        ref={setList}
        role="menu"
        tabIndex={-1}
        {...{ [MENU_ATTRIBUTE]: "" }}
        style={floatingStyles}
        onKeyDown={onKeyDown}
        onScroll={look}
        className={cn(popupPanel, "max-h-[calc(100vh-12px)] min-w-52 overflow-y-auto outline-none")}
      >
        {search && (
          <label className="mb-1 flex h-7 items-center gap-2 border-b border-border px-2 text-fg-muted">
            <Search size={13} className="shrink-0" />
            <input
              ref={field}
              value={query}
              aria-label={search.label}
              placeholder={search.label}
              spellCheck={false}
              className="min-w-0 flex-1 bg-transparent text-[13px] text-fg outline-none placeholder:text-fg-subtle"
              onChange={(event) => {
                setOpenSub(null);
                setQuery(event.target.value);
              }}
            />
          </label>
        )}
        {search && entries.length === 0 && <p className="px-2 py-1 text-xs text-fg-muted">{search.nothing}</p>}
        {entries.map((entry, index) => {
          if (entry.kind === "separator") {
            return <div key={`separator-${index}`} role="separator" className={popupSeparator} />;
          }
          if (entry.kind === "submenu") {
            const open = openSub?.id === entry.id;
            return (
              <button
                key={entry.id}
                type="button"
                role="menuitem"
                aria-haspopup="menu"
                aria-expanded={open}
                data-menu-item=""
                data-submenu={entry.id}
                data-open={open ? "" : undefined}
                tabIndex={-1}
                className={itemClass}
                onPointerEnter={(event) => {
                  event.currentTarget.focus();
                  setOpenSub({ id: entry.id, element: event.currentTarget, keyboard: false });
                }}
                onClick={(event) => setOpenSub({ id: entry.id, element: event.currentTarget, keyboard: false })}
              >
                <Lead marks={marks} icons={icons} icon={entry.icon} />
                <span className="flex-1 truncate">{entry.label}</span>
                <ChevronRight size={14} className={popupMuted} />
              </button>
            );
          }
          return (
            <button
              key={entry.id}
              type="button"
              role={entry.checked === undefined ? "menuitem" : "menuitemcheckbox"}
              aria-checked={entry.checked}
              data-menu-item=""
              aria-disabled={entry.disabled || undefined}
              tabIndex={-1}
              className={itemClass}
              onPointerEnter={(event) => {
                setOpenSub(null);
                if (!entry.disabled) event.currentTarget.focus();
              }}
              onClick={() => {
                if (!entry.disabled) onChoose(entry.onSelect);
              }}
            >
              <Lead marks={marks} icons={icons} checked={entry.checked} icon={entry.icon} />
              <span className="flex-1 truncate">{entry.label}</span>
              {entry.shortcut && <span className={cn("text-xs", popupMuted)}>{entry.shortcut}</span>}
            </button>
          );
        })}
        {more && (
          <div data-more="" aria-hidden className="pointer-events-none sticky -bottom-1 -mt-6 flex h-6 shrink-0 items-end justify-center bg-gradient-to-t from-elevated via-elevated to-transparent text-fg-muted">
            <ChevronDown size={14} />
          </div>
        )}
      </div>
      {openSub &&
        (() => {
          const entry = entries.find((e) => e.kind === "submenu" && e.id === openSub.id);
          if (!entry || entry.kind !== "submenu") return null;
          return (
            <MenuList
              key={entry.id}
              entries={entry.children}
              anchor={openSub.element}
              placement="right-start"
              onClose={onClose}
              onChoose={onChoose}
              onLeft={() => {
                openSub.element.focus();
                setOpenSub(null);
              }}
              onRight={onRight}
              autoFocus={openSub.keyboard}
            />
          );
        })()}
    </FloatingPortal>
  );
}

export interface ContextMenuProps {
  entries: MenuEntry[];
  /** Where it opens, in viewport coordinates: usually where the pointer was. */
  at: { x: number; y: number };
  /** Opened from the keyboard: focus its first item. */
  keyboard?: boolean | undefined;
  /** Finds items by their names, for a long menu. */
  search?: MenuSearch | undefined;
  onClose(): void;
}

/**
 * A menu opened at a point, as by a right click: the entries of the menu bar's menus, with
 * the same keys, which it takes while open: none reaches what is behind it. A click outside,
 * Escape or the window losing focus closes it; choosing an item closes it first, so the item
 * acts on what had focus.
 */
export function ContextMenu({ entries, at, keyboard, search, onClose }: ContextMenuProps): ReactNode {
  const anchor = useMemo<VirtualElement>(
    () => ({
      getBoundingClientRect: () => ({ x: at.x, y: at.y, left: at.x, top: at.y, right: at.x, bottom: at.y, width: 0, height: 0 }),
    }),
    [at.x, at.y],
  );
  const previous = useRef<Element | null>(document.activeElement);
  const refocus = useCallback(() => {
    if (previous.current instanceof HTMLElement) previous.current.focus({ preventScroll: true });
  }, []);
  useEffect(() => {
    // Focus goes back first; the click then takes it where it leads.
    const dismiss = () => {
      onClose();
      refocus();
    };
    const onPointerDown = (event: PointerEvent) => {
      if (!(event.target instanceof Element) || !event.target.closest(`[${MENU_ATTRIBUTE}]`)) dismiss();
    };
    const onBlur = () => dismiss();
    document.addEventListener("pointerdown", onPointerDown, true);
    window.addEventListener("blur", onBlur);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown, true);
      window.removeEventListener("blur", onBlur);
    };
  }, [onClose, refocus]);
  if (entries.length === 0) return null;
  return (
    <MenuList
      entries={entries}
      anchor={anchor}
      placement="bottom-start"
      onClose={() => {
        onClose();
        refocus();
      }}
      onChoose={(select) => {
        onClose();
        refocus();
        select();
      }}
      onLeft={() => {}}
      onRight={() => {}}
      autoFocus={keyboard ?? true}
      takeKeys
      search={search}
    />
  );
}

/**
 * An application menu bar drawn in the page, for systems without a native one in the title
 * bar. Click to open, or focus a menu and press Enter or ArrowDown; arrows, Enter and Escape
 * work as in native menus.
 */
export function MenuBar({ menus, label, className }: MenuBarProps): ReactNode {
  const [open, setOpen] = useState<{ index: number; keyboard: boolean } | null>(null);
  const buttons = useRef<(HTMLButtonElement | null)[]>([]);
  // Where focus was before the menu opened: editing items (copy, paste) act there.
  const previous = useRef<HTMLElement | null>(null);

  /** Closes the menu and gives focus back to where it was before. */
  const dismiss = useCallback(() => {
    setOpen(null);
    previous.current?.focus({ preventScroll: true });
    previous.current = null;
  }, []);

  useEffect(() => {
    if (!open) return;
    // Focus goes back first; the click then takes it where it leads.
    const onPointerDown = (event: PointerEvent) => {
      if (!(event.target instanceof Element) || !event.target.closest(`[${MENU_ATTRIBUTE}]`)) dismiss();
    };
    const onBlur = () => dismiss();
    document.addEventListener("pointerdown", onPointerDown, true);
    window.addEventListener("blur", onBlur);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown, true);
      window.removeEventListener("blur", onBlur);
    };
  }, [open, dismiss]);

  const show = (index: number, keyboard: boolean) => {
    const count = menus.length;
    if (count === 0) return;
    const wrapped = (index + count) % count;
    const active = document.activeElement;
    if (!open && active instanceof HTMLElement && !active.closest(`[${MENU_ATTRIBUTE}]`)) previous.current = active;
    setOpen({ index: wrapped, keyboard });
    if (keyboard) buttons.current[wrapped]?.focus();
  };

  /** Escape: a menu opened from the keyboard leaves focus in the bar, to go on from there. */
  const close = () => {
    if (!open?.keyboard) return dismiss();
    setOpen(null);
    buttons.current[open.index]?.focus();
  };

  const choose = (select: () => void) => {
    dismiss();
    select();
  };

  const current = open ? menus[open.index] : undefined;

  return (
    <div role="menubar" aria-label={label} {...{ [MENU_ATTRIBUTE]: "" }} className={cn("flex items-center", className)}>
      {menus.map((menu, index) => (
        <button
          key={menu.id}
          ref={(element) => {
            buttons.current[index] = element;
          }}
          type="button"
          role="menuitem"
          aria-haspopup="menu"
          aria-expanded={open?.index === index}
          className={cn(
            "h-7 cursor-default rounded-control px-2 text-[13px] text-fg outline-none transition-colors duration-150 hover:bg-hover focus-visible:ring-2 focus-visible:ring-ring",
            open?.index === index && "bg-active",
          )}
          onPointerDown={(event) => {
            if (event.button !== 0) return;
            event.preventDefault();
            if (open?.index === index) dismiss();
            else show(index, false);
          }}
          onPointerEnter={() => {
            if (open && open.index !== index) show(index, false);
          }}
          onKeyDown={(event) => {
            if (event.key === "ArrowDown" || event.key === "Enter" || event.key === " ") show(index, true);
            else if (event.key === "ArrowRight") buttons.current[(index + 1) % menus.length]?.focus();
            else if (event.key === "ArrowLeft") buttons.current[(index - 1 + menus.length) % menus.length]?.focus();
            else if (event.key === "Escape") close();
            else return;
            event.preventDefault();
          }}
        >
          {menu.label}
        </button>
      ))}
      {open && current && (
        <MenuList
          key={current.id}
          entries={current.children}
          anchor={buttons.current[open.index] ?? null}
          placement="bottom-start"
          onClose={close}
          onChoose={choose}
          onLeft={() => show(open.index - 1, true)}
          onRight={() => show(open.index + 1, true)}
          autoFocus={open.keyboard}
          takeKeys
        />
      )}
    </div>
  );
}
