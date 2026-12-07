import { FloatingPortal, autoUpdate, flip, offset, shift, useFloating, type Placement } from "@floating-ui/react";
import { ChevronRight } from "lucide-react";
import { useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";

import { cn } from "../cn.ts";

export type MenuEntry =
  | {
      kind: "item";
      id: string;
      label: string;
      /** Shown on the right, e.g. `Ctrl+O`. */
      shortcut?: string | undefined;
      disabled?: boolean | undefined;
      onSelect(): void;
    }
  | { kind: "submenu"; id: string; label: string; children: MenuEntry[] }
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

const itemClass =
  "flex h-7 w-full cursor-default items-center gap-6 rounded-control px-2 text-left text-[13px] text-fg outline-none focus:bg-hover data-[open]:bg-hover aria-disabled:text-fg-subtle aria-disabled:focus:bg-transparent";

function focusable(menu: HTMLElement | null): HTMLElement[] {
  if (!menu) return [];
  return [...menu.querySelectorAll<HTMLElement>(":scope > [role=menuitem]:not([aria-disabled=true])")];
}

/** Moves focus within a menu: `1` down, `-1` up, wrapping around. */
function moveFocus(menu: HTMLElement | null, step: 1 | -1) {
  const items = focusable(menu);
  if (items.length === 0) return;
  const current = items.indexOf(document.activeElement as HTMLElement);
  const next = current < 0 ? (step === 1 ? 0 : items.length - 1) : (current + step + items.length) % items.length;
  items[next]?.focus();
}

interface ListProps {
  entries: MenuEntry[];
  anchor: HTMLElement | null;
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
}

function MenuList({ entries, anchor, placement, onClose, onChoose, onLeft, onRight, autoFocus }: ListProps) {
  const { refs, floatingStyles } = useFloating({
    placement,
    elements: { reference: anchor },
    whileElementsMounted: autoUpdate,
    middleware: [offset(placement.startsWith("right") ? 4 : 2), flip(), shift({ padding: 6 })],
  });
  const list = useRef<HTMLDivElement | null>(null);
  const [openSub, setOpenSub] = useState<{ id: string; element: HTMLElement; keyboard: boolean } | null>(null);

  useEffect(() => {
    if (autoFocus) focusable(list.current)[0]?.focus();
  }, [autoFocus]);

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    // Keys belong to the innermost open list only.
    if (event.target instanceof HTMLElement && event.target.parentElement !== list.current) return;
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

  const setList = (element: HTMLDivElement | null) => {
    list.current = element;
    refs.setFloating(element);
  };

  return (
    <FloatingPortal>
      <div
        ref={setList}
        role="menu"
        {...{ [MENU_ATTRIBUTE]: "" }}
        style={floatingStyles}
        onKeyDown={onKeyDown}
        className="z-dropdown min-w-52 animate-pop-in rounded-popover bg-elevated p-1 shadow-popover"
      >
        {entries.map((entry, index) => {
          if (entry.kind === "separator") {
            return <div key={`separator-${index}`} role="separator" className="mx-1 my-1 h-px bg-border" />;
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
                data-submenu={entry.id}
                data-open={open ? "" : undefined}
                tabIndex={-1}
                className={itemClass}
                onPointerEnter={(event) => setOpenSub({ id: entry.id, element: event.currentTarget, keyboard: false })}
                onClick={(event) => setOpenSub({ id: entry.id, element: event.currentTarget, keyboard: false })}
              >
                <span className="flex-1 truncate">{entry.label}</span>
                <ChevronRight size={14} className="text-fg-muted" />
              </button>
            );
          }
          return (
            <button
              key={entry.id}
              type="button"
              role="menuitem"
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
              <span className="flex-1 truncate">{entry.label}</span>
              {entry.shortcut && <span className="text-xs text-fg-muted">{entry.shortcut}</span>}
            </button>
          );
        })}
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

  useEffect(() => {
    if (!open) return;
    const onPointerDown = (event: PointerEvent) => {
      if (!(event.target instanceof Element) || !event.target.closest(`[${MENU_ATTRIBUTE}]`)) setOpen(null);
    };
    const onBlur = () => setOpen(null);
    document.addEventListener("pointerdown", onPointerDown, true);
    window.addEventListener("blur", onBlur);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown, true);
      window.removeEventListener("blur", onBlur);
    };
  }, [open]);

  const show = (index: number, keyboard: boolean) => {
    const count = menus.length;
    if (count === 0) return;
    const wrapped = (index + count) % count;
    const active = document.activeElement;
    if (!open && active instanceof HTMLElement && !active.closest(`[${MENU_ATTRIBUTE}]`)) previous.current = active;
    setOpen({ index: wrapped, keyboard });
    if (keyboard) buttons.current[wrapped]?.focus();
  };

  const close = (refocus: boolean) => {
    const index = open?.index;
    setOpen(null);
    if (refocus && index !== undefined) buttons.current[index]?.focus();
  };

  const choose = (select: () => void) => {
    setOpen(null);
    previous.current?.focus();
    previous.current = null;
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
            if (open?.index === index) close(false);
            else show(index, false);
          }}
          onPointerEnter={() => {
            if (open && open.index !== index) show(index, false);
          }}
          onKeyDown={(event) => {
            if (event.key === "ArrowDown" || event.key === "Enter" || event.key === " ") show(index, true);
            else if (event.key === "ArrowRight") buttons.current[(index + 1) % menus.length]?.focus();
            else if (event.key === "ArrowLeft") buttons.current[(index - 1 + menus.length) % menus.length]?.focus();
            else if (event.key === "Escape") close(true);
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
          onClose={() => close(open.keyboard)}
          onChoose={choose}
          onLeft={() => show(open.index - 1, true)}
          onRight={() => show(open.index + 1, true)}
          autoFocus={open.keyboard}
        />
      )}
    </div>
  );
}
