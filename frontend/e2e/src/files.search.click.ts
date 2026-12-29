// Finding in files: where to look, what was looked for last, and replacing what is found.
import assert from "node:assert/strict";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

import { choose, open, openFile } from "./app.ts";

test("what is found in a scope is replaced and taken back", async () => {
  const app = await open({ "a.txt": "get(one)\nget(two)\n", "b.txt": "get(three)\n", "sub/c.txt": "get(four)\r\nend\r\n" }, { git: true });
  const { page } = app;
  const read = (name: string) => readFileSync(join(app.project, name), "utf8");
  const shot = async (name: string) => {
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: `${process.env.CLICK_SHOTS}/${name}.png` });
  };
  try {
    writeFileSync(join(app.project, "b.txt"), "get(three)\nget(3)\n");
    await app.reload();
    await openFile(page, "a.txt");
    await choose(page, "Edit", "Find in Files…");
    const find = page.getByRole("dialog", { name: "Find in Files" });
    const says = (text: string) => page.getByRole("dialog").getByText(text, { exact: true }).waitFor();
    await find.getByRole("textbox", { name: "Text to find" }).fill("get(");
    await says("5 matches in 3 files");

    const scope = async (name: string) => {
      await page.getByRole("combobox", { name: "Where to search" }).click();
      await page.getByRole("option", { name, exact: true }).click();
    };
    await scope("Open files");
    await says("2 matches in 1 file");
    await scope("Uncommitted files");
    await says("2 matches in 1 file");
    await find.getByRole("listbox", { name: "Results" }).getByText("b.txt").waitFor();
    await find.getByRole("textbox", { name: "Text to find" }).press("Enter");
    await page.getByRole("tab", { name: "b.txt" }).waitFor();

    // A folder's own menu searches under it.
    await page.getByRole("treeitem", { name: "sub" }).click({ button: "right" });
    await page.getByRole("menuitem", { name: "Find in Folder…" }).click();
    await says("1 match in 1 file");
    await shot("find-folder");
    await find.getByRole("textbox", { name: "Text to find" }).fill("");
    await find.getByRole("button", { name: "Last searches" }).click();
    await page.getByRole("menuitem", { name: "get(" }).click();
    await says("1 match in 1 file");
    await page.keyboard.press("Escape");

    await choose(page, "Edit", "Replace in Files…");
    const replace = page.getByRole("dialog", { name: "Replace in Files" });
    await scope("Whole project");
    await replace.getByRole("button", { name: "Regular expression" }).click();
    await replace.getByRole("textbox", { name: "Text to find" }).fill("get\\((\\w+)\\)");
    await replace.getByRole("textbox", { name: "Replace with" }).fill("$1.get()");
    await says("5 matches in 3 files");
    await shot("replace-files");
    await replace.getByRole("button", { name: "Replace All…" }).click();
    const preview = page.getByRole("dialog", { name: /^Replace “/ });
    await preview.getByText("three.get()").first().waitFor();
    await shot("replace-preview");
    await preview.getByRole("button", { name: "Apply", exact: true }).click();
    await page.getByText("Changed 3 files").waitFor();
    // The file that is not open keeps its line ends.
    assert.equal(read("sub/c.txt"), "four.get()\r\nend\r\n");
    await page.locator(".cm-line:visible", { hasText: "three.get()" }).waitFor();
    await page.getByRole("button", { name: "Undo", exact: true }).click();
    await page.locator(".cm-line:visible", { hasText: "get(three)" }).waitFor();
    assert.equal(read("sub/c.txt"), "get(four)\r\nend\r\n");
  } finally {
    await app.close();
  }
});
