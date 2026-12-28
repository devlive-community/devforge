// What was copied lately is listed and pasted at the cursor.
import assert from "node:assert/strict";
import { test } from "node:test";

import { choose, open, openFile, toolWindow } from "./app.ts";

test("texts copied before are chosen and pasted into the editor, a field and the terminal", async () => {
  const app = await open({ "notes.txt": "one\ntwo\nthree\n" });
  const { page } = app;
  try {
    await openFile(page, "notes.txt");
    const lines = page.locator(".cm-line");
    // Whole lines, as nothing is selected; then a part of one.
    await page.keyboard.press("ControlOrMeta+c");
    await page.keyboard.press("ArrowDown");
    await page.keyboard.press("Shift+Home");
    await page.keyboard.press("ControlOrMeta+x");
    assert.deepEqual(await lines.allTextContents(), ["one", "", "three", ""]);
    await page.keyboard.type("2");

    await choose(page, "Edit", "Paste from History…");
    const list = page.getByRole("dialog", { name: "Copied lately" });
    const rows = list.getByRole("option");
    await rows.first().waitFor();
    assert.deepEqual((await rows.allTextContents()).map((text) => text.trim()), ["two", "one"]);
    await page.keyboard.type("tw");
    await page.keyboard.press("Enter");
    await list.waitFor({ state: "detached" });
    assert.deepEqual(await lines.allTextContents(), ["one", "2two", "three", ""]);
    await page.keyboard.type("!");
    assert.deepEqual(await lines.allTextContents(), ["one", "2two!", "three", ""]);
    // One step to undo.
    await page.keyboard.press("ControlOrMeta+z");
    await page.locator(".cm-content").getByText("2two", { exact: true }).waitFor();
    await page.keyboard.press("ControlOrMeta+z");
    await page.locator(".cm-content").getByText("2", { exact: true }).waitFor();

    const search = page.getByPlaceholder("Search files");
    await search.click();
    await choose(page, "Edit", "Paste from History…");
    await rows.filter({ hasText: "two" }).click();
    assert.equal(await search.inputValue(), "two");

    await toolWindow(page, "Terminal");
    const terminal = page.getByRole("region", { name: "Terminal", exact: true });
    const screen = terminal.locator(".xterm-rows");
    await screen.getByText(/\S/).first().waitFor();
    await page.keyboard.type("echo $((40+2))");
    await choose(page, "Edit", "Paste from History…");
    await rows.filter({ hasText: "two" }).click();
    await page.keyboard.press("Enter");
    await screen.getByText("42two", { exact: true }).waitFor();

    await choose(page, "Edit", "Paste from History…");
    await rows.first().waitFor();
    await page.keyboard.press("Delete");
    await rows.filter({ hasText: "two" }).waitFor({ state: "detached" });
    await page.keyboard.press("Escape");
    await list.waitFor({ state: "detached" });
    // The keys go to the terminal again.
    await page.keyboard.type("echo $((50+3))x");
    await page.keyboard.press("Enter");
    await screen.getByText("53x", { exact: true }).waitFor();
  } finally {
    await app.close();
  }
});
