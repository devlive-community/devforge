// Rules of a .gitignore and the like: the files and folders of the project are offered while one
// is written.
import assert from "node:assert/strict";
import { test } from "node:test";

import type { Locator } from "playwright-core";

import { open } from "./app.ts";

test("a .gitignore offers the files and folders there are", async () => {
  const app = await open({
    ".gitignore": "*.log\n",
    "build-output/app.js": "",
    "build-output/maps/app.map": "",
    ".env.local": "",
    "main.txt": "",
  });
  const { page } = app;
  try {
    await page.getByRole("tree").first().getByText(".gitignore", { exact: true }).dblclick();
    await page.locator(".cm-content").click();
    await page.keyboard.press("ControlOrMeta+End");
    const list = page.locator(".cm-tooltip-autocomplete");
    await page.keyboard.type("bui");
    await list.getByText("build-output/").click();
    // A folder is written with its slash; the next one shows what is in it.
    await page.keyboard.press("Backspace");
    await page.keyboard.type("/");
    await list.getByText("app.js").waitFor();
    // They look as they do in the project view.
    const drawn = (row: Locator) => row.locator("img").first().getAttribute("src");
    const tree = page.getByRole("tree").first();
    await tree.getByText("build-output", { exact: true }).dblclick();
    const known = await drawn(tree.getByRole("treeitem", { name: /app\.js/ }).first());
    await page.locator(".cm-content").click();
    await page.keyboard.press("ControlOrMeta+End");
    await page.keyboard.press("Control+Space");
    assert.ok(known);
    assert.equal(await drawn(list.getByRole("option", { name: /app\.js/ })), known);
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: `${process.env.CLICK_SHOTS}/gitignore-icons.png` });
    await list.getByText("maps/").click();
    await page.locator(".cm-line", { hasText: /^build-output\/maps\/$/ }).waitFor();
    await page.keyboard.press("Enter");
    await page.keyboard.type(".");
    await list.getByText(".env.local").click();
    await page.locator(".cm-line", { hasText: /^\.env\.local$/ }).waitFor();
    await page.keyboard.press("Enter");
    await page.keyboard.type("*.");
    await list.getByText("*.map").waitFor();
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: `${process.env.CLICK_SHOTS}/gitignore.png` });
  } finally {
    await app.close();
  }
});

test("the ignore files of other tools offer them too, each by its own plugin", async () => {
  const names = [".dockerignore", ".npmignore", ".eslintignore", ".prettierignore"];
  const files = Object.fromEntries(names.map((name) => [name, "# Left out\n"]));
  // Without the plugin of .gitignore: none of them needs it. Without file icons, plain ones show.
  const app = await open({ ...files, "build-output/app.js": "" }, { without: ["gitignore", "file-icons"] });
  const { page } = app;
  try {
    for (const name of names) {
      await page.getByRole("tree").first().getByText(name, { exact: true }).dblclick();
      await page.getByRole("tab", { name, selected: true }).waitFor();
      const editor = page.locator(".cm-content:visible");
      await editor.click();
      await page.keyboard.press("ControlOrMeta+End");
      await page.keyboard.type("bui");
      await page.locator(".cm-tooltip-autocomplete .cm-df-fileIcon-folder svg").waitFor();
      await page.locator(".cm-tooltip-autocomplete").getByText("build-output/").click();
      await editor.locator(".cm-line", { hasText: /^build-output\/$/ }).waitFor();
      // The comment has a color of its own.
      await editor.locator(".cm-line span", { hasText: "# Left out" }).waitFor();
    }
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: `${process.env.CLICK_SHOTS}/ignores.png` });
  } finally {
    await app.close();
  }
});
