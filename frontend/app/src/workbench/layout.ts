// Layout changes, kept pure so they can be tested without a page.

import type { Anchor, Layout, ToolWindow } from "./types.ts";

/** Panel size bounds, matching the core's. */
export const MIN_PANEL = 120;
export const MAX_PANEL = 4000;

export const DEFAULT_LAYOUT: Layout = {
  left: { open: null, size: 280 },
  right: { open: null, size: 320 },
  bottom: { open: null, size: 240 },
};

/** Opens `window` in its anchor's panel, or closes the panel if it already shows it. */
export function toggle(layout: Layout, window: ToolWindow): Layout {
  const panel = layout[window.anchor];
  return { ...layout, [window.anchor]: { ...panel, open: panel.open === window.id ? null : window.id } };
}

export function close(layout: Layout, anchor: Anchor): Layout {
  return { ...layout, [anchor]: { ...layout[anchor], open: null } };
}

/** Sets a panel's size, kept within bounds and leaving `room` pixels for the editor area. */
export function resize(layout: Layout, anchor: Anchor, size: number, room = Number.POSITIVE_INFINITY): Layout {
  const max = Math.max(MIN_PANEL, Math.min(MAX_PANEL, room));
  const clamped = Math.round(Math.min(max, Math.max(MIN_PANEL, size)));
  return { ...layout, [anchor]: { ...layout[anchor], size: clamped } };
}

/** The tool windows of one anchor, in contribution order. */
export function onAnchor(windows: ToolWindow[], anchor: Anchor): ToolWindow[] {
  return windows.filter((window) => window.anchor === anchor);
}

const ANCHORS: readonly Anchor[] = ["left", "right", "bottom"];

/** A layout the project kept, read leniently; `null` when it is not one. */
export function keptLayout(kept: unknown): Layout | null {
  if (kept === null || typeof kept !== "object") return null;
  const value = kept as Record<string, unknown>;
  const layout = {} as Layout;
  for (const anchor of ANCHORS) {
    const panel = value[anchor] as { open?: unknown; size?: unknown } | null | undefined;
    if (!panel || typeof panel !== "object") return null;
    const open = typeof panel.open === "string" ? panel.open : null;
    const size = typeof panel.size === "number" && Number.isFinite(panel.size) ? panel.size : null;
    if (size === null) return null;
    layout[anchor] = { open, size: Math.min(MAX_PANEL, Math.max(MIN_PANEL, size)) };
  }
  return layout;
}

/**
 * `wanted` (the layout kept for the project) as far as `windows` allow: its sizes, and on each
 * anchor its open window if that window is there yet, else what `current` shows. `done` says
 * whether every window it opens is there, so nothing is left to wait for.
 */
export function adopt(wanted: Layout, current: Layout, windows: ToolWindow[]): { layout: Layout; done: boolean } {
  const layout = {} as Layout;
  let done = true;
  for (const anchor of ANCHORS) {
    const want = wanted[anchor];
    const there = want.open === null || windows.some((w) => w.id === want.open && w.anchor === anchor);
    if (!there) done = false;
    layout[anchor] = { open: there ? want.open : current[anchor].open, size: want.size };
  }
  return { layout, done };
}

/** Whether two layouts show the same. */
export function sameLayout(a: Layout, b: Layout): boolean {
  return ANCHORS.every((anchor) => a[anchor].open === b[anchor].open && a[anchor].size === b[anchor].size);
}

/** `layout` with every panel closed. */
export function focusedLayout(layout: Layout): Layout {
  return ANCHORS.reduce(close, layout);
}

/** `before` brought back after focus mode, but for the windows opened in it, in `now`. */
export function unfocusedLayout(now: Layout, before: Layout): Layout {
  const layout = {} as Layout;
  for (const anchor of ANCHORS) layout[anchor] = { open: now[anchor].open ?? before[anchor].open, size: now[anchor].size };
  return layout;
}
