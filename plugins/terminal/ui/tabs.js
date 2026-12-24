// Which terminals the panel's tabs show: one each, or several side by side. Kept pure so it
// can be tested without a page.

/** @typedef {{ id: number, weight: number }} Pane a terminal and its share of the width */
/** @typedef {{ panes: Pane[], focus: number }} Tab `focus`: the terminal used last */
/** @typedef {{ tabs: Tab[], active: number | null }} Tabs `active`: the terminal used last */

/** The least share of two neighbors' width that one of them keeps. */
const LEAST = 0.1;

/** @type {Tabs} */
export const NO_TABS = { tabs: [], active: null };

/** @param {Tabs} state @param {number} id */
const has = (state, id) => state.tabs.some((tab) => tab.panes.some((pane) => pane.id === id));

/**
 * The tab the terminal `id` is in.
 * @param {Tabs} state @param {number | null} id
 */
export const tabOf = (state, id) => state.tabs.find((tab) => tab.panes.some((pane) => pane.id === id));

/**
 * Terminals not shown yet, each in a tab of its own; the last one comes to the front.
 * @param {Tabs} state @param {number[]} ids @returns {Tabs}
 */
export function add(state, ids) {
  const added = ids.filter((id) => !has(state, id));
  return {
    tabs: [...state.tabs, ...added.map((id) => ({ panes: [{ id, weight: 1 }], focus: id }))],
    active: added.at(-1) ?? state.active,
  };
}

/**
 * The terminal `added` to the right of `id`, which gives it half its width.
 * @param {Tabs} state @param {number} id @param {number} added @returns {Tabs}
 */
export function split(state, id, added) {
  if (!has(state, id)) return add(state, [added]);
  return {
    tabs: state.tabs.map((tab) => {
      if (!tab.panes.some((pane) => pane.id === id)) return tab;
      const panes = tab.panes.flatMap((pane) =>
        pane.id === id ? [{ id, weight: pane.weight / 2 }, { id: added, weight: pane.weight / 2 }] : [pane],
      );
      return { panes, focus: added };
    }),
    active: added,
  };
}

/** @param {Tabs} state @param {number} id @returns {Tabs} */
export function focus(state, id) {
  if (state.active === id || !has(state, id)) return state;
  return {
    tabs: state.tabs.map((tab) => (tab.panes.some((pane) => pane.id === id) ? { ...tab, focus: id } : tab)),
    active: id,
  };
}

/**
 * Without the terminal `id`: its width goes to its neighbor, which is used next.
 * @param {Tabs} state @param {number} id @returns {Tabs}
 */
export function remove(state, id) {
  const at = state.tabs.findIndex((tab) => tab.panes.some((pane) => pane.id === id));
  const tab = state.tabs[at];
  if (!tab) return state;
  const index = tab.panes.findIndex((pane) => pane.id === id);
  const gone = tab.panes[index];
  const rest = tab.panes.filter((pane) => pane.id !== id);
  const heir = rest[Math.min(index, rest.length - 1)];
  if (!gone || !heir) {
    const tabs = state.tabs.filter((other) => other !== tab);
    const next = tabs[Math.min(at, tabs.length - 1)];
    return { tabs, active: state.active === id ? (next?.focus ?? null) : state.active };
  }
  const next = {
    panes: rest.map((pane) => (pane === heir ? { ...pane, weight: pane.weight + gone.weight } : pane)),
    focus: tab.focus === id ? heir.id : tab.focus,
  };
  return {
    tabs: state.tabs.map((other) => (other === tab ? next : other)),
    active: state.active === id ? heir.id : state.active,
  };
}

/**
 * Moves the border right of the terminal `id` so that it takes `share` of the width it and its
 * neighbor have together.
 * @param {Tabs} state @param {number} id @param {number} share @returns {Tabs}
 */
export function resize(state, id, share) {
  return {
    ...state,
    tabs: state.tabs.map((tab) => {
      const index = tab.panes.findIndex((pane) => pane.id === id);
      const left = tab.panes[index];
      const right = tab.panes[index + 1];
      if (!left || !right) return tab;
      const both = left.weight + right.weight;
      const weight = both * Math.min(Math.max(share, LEAST), 1 - LEAST);
      return { ...tab, panes: tab.panes.map((pane) => (pane === left ? { ...pane, weight } : pane === right ? { ...pane, weight: both - weight } : pane)) };
    }),
  };
}
