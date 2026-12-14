import assert from "node:assert/strict";
import { test } from "node:test";

import { attachRevealer, flushReveal, requestReveal, type Position } from "./reveals.ts";

const place: Position = { line: 9, from: 3, to: 14 };
const nextTurn = () => new Promise((resolve) => setTimeout(resolve, 0));

/** An editor that records what it showed, on screen while `visible` says so. */
function editor(visible = () => true) {
  const shown: Position[] = [];
  const reveal = (position: Position) => {
    if (!visible()) return false;
    shown.push(position);
    return true;
  };
  return { shown, reveal };
}

test("an editor created twice for a new tab shows the place both times", async () => {
  requestReveal("t-twice", place);
  const first = editor();
  const detachFirst = attachRevealer("t-twice", first.reveal);
  detachFirst();
  const second = editor();
  attachRevealer("t-twice", second.reveal);
  assert.deepEqual(first.shown, [place]);
  assert.deepEqual(second.shown, [place]);

  // Shown, the place is let go of: an editor made later starts where it likes.
  await nextTurn();
  const later = editor();
  attachRevealer("t-twice", later.reveal);
  assert.deepEqual(later.shown, []);
});

test("a hidden editor shows the place once it is on screen", async () => {
  let visible = false;
  const pane = editor(() => visible);
  attachRevealer("t-hidden", pane.reveal);
  requestReveal("t-hidden", place);
  await nextTurn();
  assert.deepEqual(pane.shown, []);

  visible = true;
  flushReveal("t-hidden");
  assert.deepEqual(pane.shown, [place]);
  await nextTurn();
  flushReveal("t-hidden");
  assert.deepEqual(pane.shown, [place]);
});

test("an editor on screen shows the place at once, and the newest one asked", () => {
  const pane = editor();
  attachRevealer("t-open", pane.reveal);
  const other: Position = { line: 2, from: 0, to: 4 };
  requestReveal("t-open", place);
  requestReveal("t-open", other);
  assert.deepEqual(pane.shown, [place, other]);
});
