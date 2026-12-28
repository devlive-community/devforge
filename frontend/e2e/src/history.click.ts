// The local history of deleted and renamed files, and of a whole folder.
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

import { open } from "./app.ts";

test("a deleted folder comes back from the local history", async () => {
  const app = await open({ "src/a.txt": "one\n", "src/deep/b.txt": "two\n", "c.txt": "three\n" });
  const { page } = app;
  const row = (name: string) => page.getByRole("treeitem").filter({ hasText: new RegExp(`^${name.replace(".", "\\.")}$`) });
  const there = (path: string) => existsSync(join(app.project, path));
  const until = async (what: string, done: () => boolean) => {
    for (const end = Date.now() + 10_000; !done(); await page.waitForTimeout(50)) assert.ok(Date.now() < end, what);
  };
  try {
    await row("src").waitFor({ timeout: 30_000 });
    await row("src").click();
    await page.keyboard.press("Delete");
    await page.getByRole("button", { name: "Move to Trash" }).click();
    await until("the folder is gone", () => !there("src"));

    // Renamed, a file keeps the history it has.
    await row("c.txt").dblclick();
    await page.getByRole("tab", { name: /c\.txt/ }).waitFor();
    await row("c.txt").click();
    await page.keyboard.press("F2");
    await page.getByRole("textbox", { name: "Name" }).fill("d.txt");
    await page.keyboard.press("Enter");
    await until("it is renamed", () => there("d.txt"));
    await row("d.txt").click({ button: "right" });
    await page.getByRole("menuitem", { name: "Show Local History" }).click();
    const window = page.getByRole("region", { name: "Local History", exact: true });
    await window.getByRole("option", { name: /Opened/ }).waitFor({ timeout: 30_000 });

    await window.getByRole("button", { name: "Add Label…" }).click();
    await page.getByRole("textbox", { name: "Label" }).fill("Before the rewrite");
    await page.getByRole("button", { name: "Add", exact: true }).click();
    await window.getByRole("option", { name: /Before the rewrite/ }).waitFor();

    await window.getByRole("combobox", { name: "Show the history of" }).click();
    await page.getByRole("option", { name: "Whole project" }).click();
    await window.getByRole("option", { name: /src.a\.txt/ }).waitFor();
    if (process.env["CLICK_SHOTS"]) await page.screenshot({ path: join(process.env["CLICK_SHOTS"], "history.png") });
    await window.getByText("Deleted files only").click();
    await window.getByRole("option", { name: /d\.txt/ }).waitFor({ state: "detached" });
    await window.getByRole("option", { name: /src.deep.b\.txt/ }).waitFor();
    assert.equal(await window.getByRole("option").count(), 2);
    await window.getByRole("option", { name: /src.a\.txt/ }).click();
    await window.getByRole("button", { name: "Restore All Deleted Then (2)" }).click();
    await page.getByText("2 files are back").waitFor();
    assert.equal(readFileSync(join(app.project, "src/a.txt"), "utf8"), "one\n");
    assert.equal(readFileSync(join(app.project, "src/deep/b.txt"), "utf8"), "two\n");
  } finally {
    await app.close();
  }
});
