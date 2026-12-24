// Every item of the context menus does something the user can see, as those of the main menu do.
import assert from "node:assert/strict";
import { test } from "node:test";

import type { Page } from "playwright-core";

import { open, openFile, silentItems } from "./app.ts";
import { FILES, QUIET } from "./quiet.ts";

/** Where a right click opens a menu. */
const POPUPS: Record<string, (page: Page) => Promise<void>> = {
  "the editor": (page) => page.locator(".cm-line:visible").nth(2).click({ button: "right", position: { x: 80, y: 8 } }),
  "a tab": (page) => page.getByRole("tab", { name: "script.sql" }).first().click({ button: "right" }),
  "a file in the project view": (page) => page.getByRole("treeitem", { name: "script.sql" }).click({ button: "right" }),
  "a folder in the project view": (page) => page.getByRole("treeitem", { name: "queries" }).click({ button: "right" }),
};

for (const [where, show] of Object.entries(POPUPS)) {
  test(`every item of the menu of ${where} answers`, async () => {
    const app = await open(FILES, { git: true });
    try {
      const silent = await silentItems(app, QUIET, () => openFile(app.page, "script.sql"), () => show(app.page));
      assert.deepEqual(silent, [], "these are off, or did nothing the user can see");
    } finally {
      await app.close();
    }
  });
}
