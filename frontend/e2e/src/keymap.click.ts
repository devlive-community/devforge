// The user's shortcuts: schemes of plugins, and the keys pressed in the text.

import assert from "node:assert/strict";
import { test } from "node:test";

import { choose, open, openFile } from "./app.ts";

test("every action of a context menu says where it is, so none looks like another", async () => {
  const app = await open({ "a.txt": "one\n" });
  const { page } = app;
  try {
    await choose(page, "File", "Settings…");
    const settings = page.getByRole("dialog", { name: "Settings" });
    await settings.getByRole("button", { name: "Keymap", exact: true }).click();
    const search = settings.getByPlaceholder("Search actions or keys");
    await search.fill("edit templates");
    await settings.getByText("Project View › New › Java", { exact: true }).waitFor();
    // Each button that adds keys names its action: the names are all different.
    await search.fill("");
    const names = await settings.getByRole("button", { name: /^Add keys for / }).evaluateAll((all) => all.map((one) => one.getAttribute("aria-label")));
    assert.ok(names.length > 200, `${names.length} actions`);
    assert.deepEqual(names.filter((name, index) => names.indexOf(name) !== index), []);
  } finally {
    await app.close();
  }
});

test("a key scheme gives the actions its keys, in the text too", async () => {
  const app = await open({ "a.txt": "one\ntwo\n" });
  const { page } = app;
  try {
    await openFile(page, "a.txt", 1);
    await choose(page, "File", "Settings…");
    const settings = page.getByRole("dialog", { name: "Settings" });
    await settings.getByLabel("Search settings").fill("keymap");
    await settings.getByRole("button", { name: "Keymap", exact: true }).click();
    const scheme = settings.getByRole("combobox", { name: "Shortcuts scheme" });
    const clashes = settings.getByRole("status");
    const keys = settings.getByPlaceholder("Search actions or keys");
    await keys.fill("platform.gotoDeclaration");
    for (const [name, key] of [
      ["Eclipse", "F3"],
      ["Sublime Text", "F12"],
      ["VS Code", "F12"], // df-allow: forbidden-words the scheme's name
    ] as const) {
      await scheme.click();
      await page.getByRole("option", { name }).click();
      await settings.getByRole("button", { name: `Remove ${key}`, exact: true }).waitFor();
      assert.equal(await clashes.count(), 0, `${name} has no clashes`);
    }
    // A key of the user's own goes before the scheme's, and stays when it is changed.
    await settings.getByRole("button", { name: "Remove F12", exact: true }).click();
    await settings.getByRole("button", { name: "Remove F12", exact: true }).waitFor({ state: "detached" });
    await settings.getByRole("button", { name: "Reset to default" }).click();
    await settings.getByRole("button", { name: "Remove F12", exact: true }).waitFor();
    await settings.getByRole("button", { name: "Close" }).click();

    // A chord pressed in the text: its second key does not type.
    await page.locator(".cm-content").click();
    const project = page.getByRole("tree").first();
    await project.waitFor();
    await page.keyboard.press("ControlOrMeta+k");
    await page.keyboard.press("z");
    await project.waitFor({ state: "hidden" });
    assert.equal((await page.locator(".cm-content").innerText()).trim(), "one\ntwo");
    await page.keyboard.press("ControlOrMeta+k");
    await page.keyboard.press("z");
    await project.waitFor();
    // One key starts debugging, or goes on.
    await page.keyboard.press("F5");
    await page.getByRole("dialog").waitFor();
  } finally {
    await app.close();
  }
});
