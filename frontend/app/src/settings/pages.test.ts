import assert from "node:assert/strict";
import { test } from "node:test";

import { guestsOf, hostOf, placeOf } from "./pages.ts";

const PAGES = [
  { id: "ai", parent: null, groups: [{ id: "models", title: "m" }, { id: "agent", title: "a" }] },
  { id: "maker", parent: "ai", group: "models" },
  { id: "lost", parent: "ai", group: "gone" },
  { id: "java", parent: null },
  { id: "maven", parent: "java" },
];

test("settings of a plugin are shown in the group they name", () => {
  assert.deepEqual(placeOf(PAGES, "maker"), { page: "ai", group: "models" });
  assert.deepEqual(guestsOf(PAGES, "ai").map((page) => page.id), ["maker"]);
});

test("a group can be asked for by name", () => {
  assert.deepEqual(placeOf(PAGES, "ai#agent"), { page: "ai", group: "agent" });
});

test("a page without a host for its group stands by itself", () => {
  assert.equal(hostOf(PAGES, PAGES[2]!), undefined);
  assert.deepEqual(placeOf(PAGES, "lost"), { page: "lost", group: null });
  assert.deepEqual(placeOf(PAGES, "maven"), { page: "maven", group: null });
});
