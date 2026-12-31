// Files of a kind nothing knows: how to open them is asked, kept, and can be changed.
import assert from "node:assert/strict";
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

import { choose, open } from "./app.ts";

test("a file of an unknown kind is asked about once, and can be opened another way later", async () => {
  const app = await open({ "one.a": '{ "x": true }\n', "two.a": '{ "y": true }\n', "bin.zz": "x", "plain.txt": "known\n", LICENSE: "free\n" });
  const { page, project } = app;
  try {
    writeFileSync(join(project, "bin.zz"), Buffer.from([1, 0, 2, 3]));
    const item = (name: string) => page.getByRole("treeitem", { name, exact: true });
    const tab = (name: string) => page.getByRole("tab", { name });
    const dialog = page.getByRole("dialog", { name: /^Open / });
    const way = (name: RegExp) => dialog.getByRole("radio", { name });

    // What is known, or has no ending, opens at once.
    await item("plain.txt").dblclick();
    await page.getByText("known").waitFor();
    await item("LICENSE").dblclick();
    await page.getByText("free").waitFor();

    // Nothing opens until it is said how.
    await item("one.a").dblclick();
    await dialog.waitFor();
    await dialog.getByRole("button", { name: "Cancel" }).click();
    await dialog.waitFor({ state: "hidden" });
    assert.equal(await tab("one.a").count(), 0);

    // One click shows a file only until the next; after an answer it stays.
    await item("one.a").click();
    await dialog.waitFor();
    assert.equal(await way(/^Text/).getAttribute("aria-checked"), "true");
    await dialog.getByRole("button", { name: "Open", exact: true }).click();
    await tab("one.a").waitFor();
    // Not the brackets marked beside the caret.
    const words = page.locator(".cm-line:visible span").filter({ hasText: /^true$/ });
    assert.equal(await words.count(), 0, "plain text has no colors");

    // From then on it is the way for the kind.
    await item("two.a").dblclick();
    await tab("two.a").waitFor();
    assert.equal(await dialog.count(), 0);

    // Another way from the menu, for all open files of the kind.
    await item("two.a").click({ button: "right" });
    await page.getByRole("menuitem", { name: "Open With…" }).click();
    await way(/^Another kind/).click();
    assert.equal(await dialog.getByRole("button", { name: "Open", exact: true }).isDisabled(), true);
    await dialog.getByRole("combobox", { name: "Kind of file" }).fill(".json");
    await dialog.getByRole("button", { name: "Open", exact: true }).click();
    await words.first().waitFor();
    await tab("one.a").click();
    await words.first().waitFor();

    // Bytes that no one knows either.
    await item("bin.zz").dblclick();
    await way(/^Bytes/).click();
    await dialog.getByRole("button", { name: "Open", exact: true }).click();
    await tab("bin.zz").waitFor();
    await page.getByText("01 00 02 03").or(page.getByText("00000000")).first().waitFor();
  } finally {
    await app.close();
  }
});

test("the settings hold how kinds of files are opened", async () => {
  const app = await open({ "one.a": '{ "x": true }\n' }, { settings: { "editor.fileTypes": { ".a": "text" } } });
  const { page } = app;
  try {
    await page.getByRole("treeitem", { name: "one.a" }).dblclick();
    await page.getByRole("tab", { name: "one.a" }).waitFor();
    await choose(page, "File", "Settings…");
    const settings = page.getByRole("dialog", { name: "Settings" });
    await settings.getByRole("button", { name: "Editor", exact: true }).click();
    const add = settings.getByRole("textbox", { name: "Add a kind of file" });
    await add.fill("*.b");
    await add.press("Enter");
    await settings.getByText(".b", { exact: true }).waitFor();
    await settings.getByRole("button", { name: "Ask again about .a files" }).click();
    await settings.getByText(".a", { exact: true }).waitFor({ state: "hidden" });
  } finally {
    await app.close();
  }
});
