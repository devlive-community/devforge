// Which tool windows have a button on their stripe, and how many of them fit.

import type { ToolWindow } from "./types.ts";

/** The user's choices, by window id (`appearance.toolWindowButtons`). */
export type ButtonChoices = Record<string, boolean>;

export function choicesOf(value: unknown): ButtonChoices {
  if (typeof value !== "object" || value === null) return {};
  return Object.fromEntries(Object.entries(value).filter((entry): entry is [string, boolean] => typeof entry[1] === "boolean"));
}

/** Whether `window` has a button: as the user chose, else as its plugin did. */
export const hasButton = (window: ToolWindow, choices: ButtonChoices): boolean => choices[window.id] ?? window.button ?? true;

/** The buttons at the bottom, all of them: they scroll where they do not fit. */
export const scrolled = (bottom: ToolWindow[], choices: ButtonChoices, open: (window: ToolWindow) => boolean): ToolWindow[] =>
  bottom.filter((window) => hasButton(window, choices) || open(window));

/** The first `count` of `windows`; the open one takes the last place if it is not among them. */
function first(windows: ToolWindow[], count: number, open: (window: ToolWindow) => boolean): ToolWindow[] {
  const shown = windows.slice(0, Math.max(0, count));
  const left = windows.slice(shown.length).find(open);
  if (left) shown.splice(Math.max(0, shown.length - 1), 1, left);
  return shown;
}

export interface Fitted {
  top: ToolWindow[];
  bottom: ToolWindow[];
  /** Those without a button now. */
  rest: ToolWindow[];
}

/**
 * The buttons of a stripe with room for `room` of them, the one for the rest among them. An
 * open window always has its button, so that it can be closed where it was opened.
 */
export function fitted(top: ToolWindow[], bottom: ToolWindow[], choices: ButtonChoices, open: (window: ToolWindow) => boolean, room: number): Fitted {
  const wanted = (window: ToolWindow) => hasButton(window, choices) || open(window);
  const [above, below] = [top.filter(wanted), bottom.filter(wanted)];
  const all = above.length + below.length === top.length + bottom.length;
  if (above.length + below.length + (all ? 0 : 1) <= room) {
    return { top: above, bottom: below, rest: [...top, ...bottom].filter((window) => !wanted(window)) };
  }
  const places = Math.max(0, room - 1);
  const under = Math.min(below.length, Math.max(Math.floor(places / 2), places - above.length));
  const shown = { top: first(above, places - under, open), bottom: first(below, under, open) };
  const there = new Set([...shown.top, ...shown.bottom]);
  return { ...shown, rest: [...top, ...bottom].filter((window) => !there.has(window)) };
}
