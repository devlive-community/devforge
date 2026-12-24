// Every item of the main menu and its submenus does something the user can see, if only saying why
// it cannot.
import assert from "node:assert/strict";
import { test } from "node:test";

import { open, openFile, silentItems } from "./app.ts";
import { FILES, QUIET } from "./quiet.ts";

for (const menu of ["File", "Edit", "Navigate", "Refactor", "Run", "VCS", "Window"]) {
  test(`every item of ${menu} answers`, async () => {
    const app = await open(FILES, { git: true });
    try {
      const silent = await silentItems(
        app,
        QUIET,
        () => openFile(app.page, "script.sql"),
        () => app.page.getByRole("menubar").getByRole("menuitem", { name: menu, exact: true }).click(),
      );
      assert.deepEqual(silent, [], "these are off, or did nothing the user can see");
    } finally {
      await app.close();
    }
  });
}
