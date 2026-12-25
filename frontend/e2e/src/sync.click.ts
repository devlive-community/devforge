// The same settings on several computers, through a folder they share.
import assert from "node:assert/strict";
import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { test } from "node:test";

import { choose, open } from "./app.ts";

test("settings are shared with another computer through a folder", async () => {
  const app = await open({ "one.txt": "first\n" }, { settings: { "editor.tabSize": 2 } });
  const { page } = app;
  // The folder the host chooses when a dialog asks for one.
  const folder = join(dirname(app.project), "home", "devforge-settings");
  try {
    await choose(page, "File", "Settings…");
    const dialog = page.getByRole("dialog", { name: "Settings" });
    await dialog.getByRole("button", { name: "Settings Sync" }).click();
    await dialog.getByRole("button", { name: "Choose Folder…" }).click();
    await dialog.getByText("No other computer uses this folder yet").waitFor();
    const [own] = readdirSync(folder);
    assert.ok(own);
    const shared = JSON.parse(readFileSync(join(folder, own), "utf8")) as { settings: Record<string, { value: unknown }> };
    assert.equal(shared.settings["editor.tabSize"]?.value, 2);

    const at = Date.now() + 1000;
    const other = { schema: 1, settings: { "editor.tabSize": { value: 7, at } }, keymap: {} };
    writeFileSync(join(folder, "other.json"), JSON.stringify(other));
    await dialog.getByRole("button", { name: "Sync Now" }).click();
    await dialog.getByText("Shared with 1 other computer").waitFor();
    await dialog.getByRole("button", { name: "Editor", exact: true }).click();
    await dialog.locator('input[value="7"]').waitFor();

    await dialog.getByRole("button", { name: "Settings Sync" }).click();
    await dialog.getByRole("button", { name: "Stop Syncing" }).click();
    await dialog.getByRole("button", { name: "Choose Folder…" }).waitFor();
    assert.equal(readdirSync(folder).length, 2);
  } finally {
    await app.close();
  }
});
