import assert from "node:assert/strict";
import { test } from "node:test";

import { searchSettings } from "./search.ts";

const PAGES = [
  {
    id: "ai",
    plugin: "p",
    title: "ai.title",
    properties: [
      { key: "ai.agentMode", schema: { title: "mode", description: "modeHint", "x-enumTitles": ["ask", "auto"] } },
      { key: "ai.web", schema: { title: "web" } },
    ],
  },
  { id: "editor", plugin: "p", title: "editor.title", properties: [{ key: "editor.fontSize", schema: { title: "font" } }] },
];
const WORDS: Record<string, string> = {
  "ai.title": "AI",
  "editor.title": "编辑器",
  mode: "Agent mode",
  modeHint: "What an agent may do",
  ask: "Ask first",
  auto: "Automatic",
  web: "Search the web",
  font: "字号",
};
const find = (query: string) =>
  searchSettings(PAGES, query, (_, message) => WORDS[message] ?? message).flatMap((page) => page.properties.map((p) => p.key));

test("settings are found by all that is shown of them", () => {
  assert.deepEqual(find("automatic"), ["ai.agentMode"]);
  assert.deepEqual(find("  AGENT may "), ["ai.agentMode"]);
  assert.deepEqual(find("fontsize"), ["editor.fontSize"]);
  assert.deepEqual(find("编辑器 字"), ["editor.fontSize"]);
  // A page's name finds all of it.
  assert.deepEqual(find("ai"), ["ai.agentMode", "ai.web"]);
  assert.deepEqual(find("agent font"), []);
  assert.deepEqual(find(" "), []);
});
