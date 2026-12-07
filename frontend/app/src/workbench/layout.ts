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
