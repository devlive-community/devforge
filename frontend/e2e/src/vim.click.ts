// Editing with the keys of the Vim plugin: modes, operators, undo, search, commands and settings.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

import { choose, open, openFile } from "./app.ts";

const patient = { timeout: 30_000 };

test("the text is edited with Vim's keys", async () => {
  const app = await open(
    { "notes.txt": "one two\nthree four\nfive\n" },
    { settings: { "vim.enabled": true } },
  );
  const { page } = app;
  try {
    await openFile(page, "notes.txt", 1);
    const lines = page.locator(".cm-content .cm-line");
    const mode = page.locator(".cm-df-keys [role=status]");
    const block = page.locator(".cm-df-block");
    const line = (number: number, text: string) =>
      lines.nth(number - 1).filter({ hasText: new RegExp(`^${text}$`) }).waitFor(patient);
    await mode.filter({ hasText: /^NORMAL$/ }).waitFor(patient);
    await page.keyboard.press("Home");
    await block.filter({ hasText: "o" }).waitFor(patient);

    // Letters are commands, not text.
    await page.keyboard.type("dw");
    await line(1, "two");
    await page.keyboard.type("jcw");
    await mode.filter({ hasText: /^INSERT$/ }).waitFor(patient);
    await page.keyboard.type("3 x");
    await page.keyboard.press("Escape");
    await line(2, "3 x four");
    // Inserting, and what began it, is one step.
    await page.keyboard.type("u");
    await line(2, "three four");
    await block.filter({ hasText: "t" }).waitFor(patient);
    await page.keyboard.press("Control+r");
    await line(2, "3 x four");

    await page.keyboard.type("Vy");
    await page.keyboard.type("Gp");
    await page.keyboard.type("/five");
    await page.locator(".cm-df-keys-line", { hasText: "/five" }).waitFor(patient);
    await page.keyboard.press("Enter");
    await block.filter({ hasText: "f" }).waitFor(patient);
    await page.keyboard.type(":%s/four/4/g");
    await page.keyboard.press("Enter");
    await line(2, "3 x 4");

    // Selecting with the mouse is a selection of Vim's.
    await lines.nth(2).dblclick();
    await mode.filter({ hasText: /^VISUAL$/ }).waitFor(patient);
    await page.keyboard.type("U");
    await line(3, "FIVE");

    await page.keyboard.type(":wq");
    await page.keyboard.press("Enter");
    await page.getByRole("tab", { name: "notes.txt" }).waitFor({ state: "detached", ...patient });
    assert.equal(readFileSync(join(app.project, "notes.txt"), "utf8"), "two\n3 x 4\nFIVE\n\n3 x 4");
  } finally {
    await app.close();
  }
});

test("the keys are turned on and off in the settings", async () => {
  const app = await open({ "notes.txt": "one two\n" });
  const { page } = app;
  try {
    await openFile(page, "notes.txt", 1);
    await page.keyboard.press("Home");
    await page.keyboard.type("x");
    const first = page.locator(".cm-content .cm-line").first();
    await first.filter({ hasText: /^xone two$/ }).waitFor(patient);
    const turn = async () => {
      await choose(page, "File", "Settings…");
      const settings = page.getByRole("dialog", { name: "Settings" });
      await settings.getByRole("searchbox").first().fill("Vim");
      await settings.getByText("Vim Keys", { exact: true }).first().click(patient);
      await settings.getByRole("switch", { name: "Edit with Vim’s keys" }).click(patient);
      await settings.getByRole("button", { name: "Close" }).click(patient);
    };
    await turn();
    await page.locator(".cm-df-keys", { hasText: "NORMAL" }).waitFor(patient);
    await first.click();
    await page.keyboard.press("Home");
    await page.keyboard.type("x");
    await first.filter({ hasText: /^one two$/ }).waitFor(patient);
    await turn();
    await page.locator(".cm-df-keys").waitFor({ state: "detached", ...patient });
  } finally {
    await app.close();
  }
});
