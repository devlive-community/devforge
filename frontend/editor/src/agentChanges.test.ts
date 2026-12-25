import assert from "node:assert/strict";
import { test } from "node:test";

import { EditorState, Text } from "@codemirror/state";

import { absorbed, agentBase, agentChanges, agentChangesOf, coreOrigin, setAgentBase, type AgentChangeHandlers } from "./agentChanges.ts";
import { lineChanges } from "./lineChanges.ts";

const BASE = "one\ntwo\nthree\nfour\n";
const NOW = "one\nTWO\nnew\nthree\nfour\n";

function typed(base: string, text: string, at: string, insert: string, remove = 0): string {
  const from = text.indexOf(at);
  return absorbed(base, Text.of(text.split("\n")), lineChanges(base, text), [{ from, to: from + remove, insert }]);
}

test("typing away from the agent's changes goes into the base", () => {
  assert.equal(typed(BASE, NOW, "one", "x"), "xone\ntwo\nthree\nfour\n");
  assert.equal(typed(BASE, NOW, "four", "3b\n"), "one\ntwo\nthree\n3b\nfour\n");
  assert.equal(typed(BASE, NOW, "hree", "", 4), "one\ntwo\ntfour\n".replace("tfour", "t\nfour"));
});

test("typing in one of them stays the agent's", () => {
  assert.equal(typed(BASE, NOW, "WO", "x"), BASE);
  assert.equal(typed(BASE, NOW, "ne\n", "", 4), BASE);
});

test("the base keeps its line breaks", () => {
  assert.equal(typed("one\r\ntwo\r\n", "one\nTWO\n", "one", "0\n"), "0\r\none\r\ntwo\r\n");
});

test("typing at the end of the text, and round lines taken away", () => {
  const end = absorbed(BASE, Text.of(NOW.split("\n")), lineChanges(BASE, NOW), [{ from: NOW.length, to: NOW.length, insert: "five\n" }]);
  assert.equal(end, `${BASE}five\n`);
  const gone = "one\nthree\nfour\n";
  assert.equal(typed(BASE, gone, "three", "x"), "one\ntwo\nxthree\nfour\n");
  assert.equal(typed(BASE, gone, "ne\nth", "", 5), BASE);
});

const handlers: AgentChangeHandlers = {
  texts: { title: String, change: "", accept: "", reject: "", acceptAll: "", rejectAll: "", previous: "", next: "" },
  changed() {},
  rejectAll() {},
};

test("the core's changes are the agent's, and undo brings back what was compared", () => {
  let state = EditorState.create({ doc: BASE, extensions: agentChanges() });
  const change = (from: number, to: number, insert: string, origin?: string) => {
    state = state.update({ changes: { from, to, insert }, annotations: origin ? coreOrigin.of(origin) : [] }).state;
  };
  state = state.update({ effects: setAgentBase.of({ base: BASE, handlers }) }).state;
  change(4, 7, "TWO", "plugin");
  assert.equal(agentChangesOf(state).length, 1);
  change(0, 0, "x");
  assert.equal(agentBase(state), `x${BASE}`);
  assert.equal(agentChangesOf(state).length, 1);
  change(0, 1, "", "undo");
  assert.equal(agentBase(state), BASE);
  change(4, 7, "two", "undo");
  assert.equal(agentChangesOf(state).length, 0);
  change(4, 7, "TWO", "redo");
  assert.equal(agentChangesOf(state).length, 1);
});
