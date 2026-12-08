// One look for everything that pops up over the page: select lists, menus, popovers and
// tooltips. Desktop-like: a tight panel with a hairline edge and a short shadow, compact rows,
// and the row under the pointer or keyboard filled with the accent color.

/** The panel of a list or menu. */
export const popupPanel =
  "z-dropdown animate-fade-in overflow-auto rounded-popover bg-elevated p-1 shadow-popover outline-none";

/**
 * One row of a list or menu. The highlighted row (`data-active`, keyboard focus or an open
 * submenu) takes the accent color; secondary parts marked `popup-muted` follow it.
 */
export const popupItem =
  "group flex h-6 w-full cursor-default select-none items-center gap-2 rounded-[4px] px-2 text-left text-[13px] text-fg outline-none " +
  "data-[active]:bg-primary data-[active]:text-fg-on-primary focus:bg-primary focus:text-fg-on-primary data-[open]:bg-primary data-[open]:text-fg-on-primary " +
  "aria-disabled:text-fg-subtle aria-disabled:focus:bg-transparent aria-disabled:focus:text-fg-subtle";

/** Secondary text in a row (shortcuts, arrows, details): muted until the row is highlighted. */
export const popupMuted =
  "text-fg-muted group-data-[active]:text-fg-on-primary/80 group-focus:text-fg-on-primary/80 group-data-[open]:text-fg-on-primary/80 group-aria-disabled:text-fg-subtle";

/** A line between groups of rows. */
export const popupSeparator = "mx-2 my-1 h-px bg-border";
