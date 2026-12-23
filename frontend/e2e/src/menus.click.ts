// Every item of the main menu does something the user can see, if only saying why it cannot.
import assert from "node:assert/strict";
import { test } from "node:test";

import { changes, choose, open, openFile, settled } from "./app.ts";

/** Items that rightly show nothing here, each with the reason. */
const QUIET: Record<string, string> = {
  "Open…": "the system's dialog, which is cancelled",
  "Open File…": "the system's dialog, which is cancelled",
  "Import Settings…": "the system's dialog, which is cancelled",
  "Save All": "nothing is unsaved",
  Undo: "nothing was typed; see editing.click.ts",
  Redo: "nothing was undone; see editing.click.ts",
  Copy: "goes to the clipboard",
  Paste: "a page may not read the clipboard",
  "Shrink Selection": "nothing was expanded; see editing.click.ts",
  "Select in Project View": "the file is selected there already",
  Minimize: "there is no window",
  Zoom: "there is no window",
};

const FILES = { "script.sql": "create table users (id int, name text);\n\nselect name from users;\n", "notes.json": "{}\n" };

for (const menu of ["File", "Edit", "Navigate", "Refactor", "Run", "VCS", "Window"]) {
  test(`every item of ${menu} answers`, async () => {
    const app = await open(FILES);
    const { page } = app;
    try {
      await openFile(page, "script.sql");
      await page.getByRole("menubar").getByRole("menuitem", { name: menu, exact: true }).click();
      const items = await page
        .getByRole("menu")
        .locator(":scope > [role=menuitem]:not([aria-disabled=true]) > span:first-child")
        .allTextContents();
      await page.keyboard.press("Escape");
      const silent: string[] = [];
      for (const item of items) {
        if (item in QUIET) continue;
        await app.reload();
        await openFile(page, "script.sql");
        const before = await settled(page);
        await choose(page, menu, item);
        // A submenu shows itself; its items are the plugins' or have tests of their own.
        if (!(await changes(page, before))) silent.push(item);
      }
      assert.deepEqual(silent, [], "these did nothing the user can see");
    } finally {
      await app.close();
    }
  });
}
