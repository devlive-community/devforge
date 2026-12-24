// Comparing files, and files that belong to no project.
import assert from "node:assert/strict";
import { test } from "node:test";

import { choose, open, openFile } from "./app.ts";

test("a file is compared with another one, and a selection with a pasted text", async () => {
  const app = await open({ "one.txt": "same\nleft side\n", "two.txt": "same\nright side\n", "sub/three.txt": "other\n" });
  const { page } = app;
  const dialog = page.getByRole("dialog");
  try {
    await openFile(page, "one.txt");
    await openFile(page, "two.txt");
    await choose(page, "Edit", "Compare With File…");
    await dialog.getByRole("option", { name: "one.txt" }).waitFor();
    // The file itself is not offered.
    assert.equal(await dialog.getByRole("option", { name: "two.txt" }).count(), 0);
    await page.keyboard.type("three");
    await dialog.getByRole("option", { name: /three\.txt/ }).waitFor();
    await page.keyboard.press("Enter");
    await dialog.locator(".cm-line", { hasText: "other" }).waitFor();
    await dialog.locator(".cm-line", { hasText: "right side" }).waitFor();
    await dialog.getByRole("button", { name: "Close" }).click();

    await page.locator(".cm-line:visible", { hasText: "right side" }).click({ clickCount: 3 });
    await choose(page, "Edit", "Compare With Clipboard");
    await dialog.getByRole("textbox").fill("right");
    await dialog.getByRole("button", { name: "Compare", exact: true }).click();
    await dialog.getByText("Selection in two.txt").waitFor();
    assert.equal(await dialog.locator(".cm-line", { hasText: "same" }).count(), 0);
  } finally {
    await app.close();
  }
});

test("a scratch file is made, edited and found again", async () => {
  const app = await open({ "one.txt": "first\n" });
  const { page } = app;
  const dialog = page.getByRole("dialog");
  try {
    await page.getByRole("treeitem", { name: "one.txt" }).waitFor();
    await choose(page, "File", "New Scratch File…");
    // The menu is answered a moment later; what is typed goes to the list then, without a click.
    await dialog.locator("input:focus").waitFor();
    await page.keyboard.type("sql");
    await dialog.getByRole("option", { name: /SQL/ }).waitFor();
    await page.keyboard.press("Enter");
    await page.getByRole("tab", { name: /scratch\.sql/ }).waitFor();
    await page.locator(".cm-content:visible").click();
    await page.keyboard.type("select 42;");
    await choose(page, "File", "Save All");
    await choose(page, "File", "Close Tab");
    await page.getByRole("tab", { name: /scratch\.sql/ }).waitFor({ state: "detached" });

    await choose(page, "File", "Scratch Files…");
    await dialog.getByRole("option", { name: /select 42;/ }).click();
    await page.locator(".cm-line:visible", { hasText: "select 42;" }).waitFor();
  } finally {
    await app.close();
  }
});
