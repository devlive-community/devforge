// The bar that finds and replaces in the file: what is typed is found at once and counted.
import assert from "node:assert/strict";
import { test } from "node:test";

import { choose, open, openFile } from "./app.ts";

test("places are found, counted and replaced, and a line is gone to", async () => {
  const app = await open({ "notes.txt": "one two\nOne three\nbone\nfour one\n", "other.txt": "\n" });
  const { page } = app;
  const shot = async (name: string) => {
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: `${process.env.CLICK_SHOTS}/${name}.png` });
  };
  try {
    await openFile(page, "notes.txt");
    const bar = page.getByRole("search", { name: "Find" });
    const count = bar.getByRole("status");
    const find = bar.getByRole("textbox", { name: "Find", exact: true });
    const says = (text: string) => count.filter({ hasText: new RegExp(`^${text}$`) }).waitFor();
    await page.locator(".cm-content:visible").press("ControlOrMeta+Home");
    await choose(page, "Edit", "Find…");
    await find.pressSequentially("one");
    await says("1 of 4");
    await find.press("Enter");
    await says("2 of 4");
    await find.press("Shift+Enter");
    await find.press("Shift+Enter");
    await says("4 of 4");
    await shot("search");

    await bar.getByRole("button", { name: "Match case" }).click();
    await says("[123] of 3");
    await bar.getByRole("button", { name: "Whole words" }).click();
    await says("[12] of 2");
    await bar.getByRole("button", { name: "Regular expression" }).click();
    await find.fill("(");
    await says("Not a valid expression");
    assert.equal(await bar.getByRole("button", { name: "Next place" }).isDisabled(), true);
    await find.fill("nothing");
    await says("Nothing found");
    await shot("search-none");
    await find.fill("(\\w+) one");
    await says("1 of 1");

    await choose(page, "Edit", "Replace…");
    const replace = bar.getByRole("textbox", { name: "Replace with" });
    await replace.fill("$1 five");
    await shot("search-replace");
    await replace.press("Enter");
    const line = (text: string) => page.locator(".cm-line:visible", { hasText: new RegExp(`^${text}$`) }).waitFor();
    await line("four five");
    await bar.getByRole("button", { name: "Regular expression" }).click();
    await bar.getByRole("button", { name: "Whole words" }).click();
    await find.fill("one");
    await replace.fill("1");
    await bar.getByRole("button", { name: "Replace All" }).click();
    await line("1 two");
    await line("b1");
    await line("One three");

    await find.press("Escape");
    await bar.waitFor({ state: "detached" });
    // What is selected is looked for next.
    await page.locator(".cm-line:visible", { hasText: "One three" }).dblclick({ position: { x: 60, y: 8 } });
    await choose(page, "Edit", "Find…");
    await says("1 of 1");
    assert.equal(await find.inputValue(), "three");
    await find.press("Escape");
    await choose(page, "Edit", "Find Next");
    await page.locator(".cm-activeLine:visible", { hasText: "One three" }).waitFor();

    await choose(page, "Navigate", "Line…");
    const at = page.locator(".cm-goto-line input");
    await at.fill("3:1");
    await shot("goto-line");
    await at.press("Enter");
    await page.locator(".cm-activeLine:visible", { hasText: "b1" }).waitFor();
  } finally {
    await app.close();
  }
});
