import assert from "node:assert/strict";
import { test } from "node:test";

import { NO_TABS, add, focus, remove, resize, split } from "../ui/tabs.js";

/** The terminals of each tab, the one used last marked. @param {import("../ui/tabs.js").Tabs} state */
const shown = ({ tabs, active }) =>
  tabs.map((tab) => tab.panes.map((pane) => `${pane.id}${pane.id === active ? "*" : ""}`).join("|")).join(" ");

test("terminals get tabs of their own and are split side by side", () => {
  let state = add(NO_TABS, [1, 2]);
  assert.equal(shown(state), "1 2*");
  assert.equal(shown(add(state, [1])), "1 2*");
  state = split(state, 1, 3);
  assert.equal(shown(state), "1|3* 2");
  state = split(focus(state, 1), 1, 4);
  assert.equal(shown(state), "1|4*|3 2");
  assert.deepEqual(state.tabs[0]?.panes.map((pane) => pane.weight), [0.25, 0.25, 0.5]);
  assert.equal(shown(split(state, 99, 5)), "1|4|3 2 5*");
});

test("a closed terminal leaves its width and the keys to its neighbor", () => {
  let state = split(split(add(NO_TABS, [1, 2]), 1, 3), 3, 4);
  assert.equal(shown(state), "1|3|4* 2");
  state = remove(state, 4);
  assert.equal(shown(state), "1|3* 2");
  assert.deepEqual(state.tabs[0]?.panes.map((pane) => pane.weight), [0.5, 0.5]);
  // Another tab in front stays there.
  assert.equal(shown(remove(focus(state, 2), 3)), "1 2*");
  assert.equal(shown(remove(remove(state, 3), 1)), "2*");
  assert.deepEqual(remove(add(NO_TABS, [1]), 1), NO_TABS);
  assert.equal(remove(state, 99), state);
});

test("a tab remembers the terminal used last in it", () => {
  let state = split(add(NO_TABS, [1, 2]), 1, 3);
  state = focus(focus(state, 1), 2);
  assert.equal(state.tabs[0]?.focus, 1);
  assert.equal(shown(remove(state, 2)), "1*|3");
});

test("a border moves between two terminals and leaves each some room", () => {
  const state = split(add(NO_TABS, [1]), 1, 2);
  const weights = (/** @type {number} */ share) => resize(state, 1, share).tabs[0]?.panes.map((pane) => pane.weight);
  assert.deepEqual(weights(0.25), [0.25, 0.75]);
  assert.deepEqual(weights(-3), [0.1, 0.9]);
  // There is no border right of the last one.
  assert.deepEqual(resize(state, 2, 0.3), state);
});
