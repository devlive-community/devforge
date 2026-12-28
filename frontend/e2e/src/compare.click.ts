// Comparing files, and files that belong to no project.
import assert from "node:assert/strict";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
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

test("two folders are compared, and files copied from one to the other", async () => {
  const app = await open({ "one/same.txt": "same\n", "one/sub/changed.txt": "left side\n", "one/mine.txt": "mine\n", "one/build/out.txt": "built\n" });
  const { page, project } = app;
  // The folder the host chooses when a dialog asks for one.
  const other = join(dirname(project), "home");
  const dialog = page.getByRole("dialog", { name: "Compare folders" });
  const row = (name: string) => dialog.getByRole("option").filter({ hasText: name });
  try {
    mkdirSync(join(other, "sub"), { recursive: true });
    writeFileSync(join(other, "same.txt"), "same\n");
    writeFileSync(join(other, "sub", "changed.txt"), "right side\n");
    writeFileSync(join(other, "theirs.txt"), "theirs\n");
    await page.getByRole("treeitem", { name: "one" }).click({ button: "right" });
    await page.getByRole("menuitem", { name: "Compare With Folder…" }).click();
    await row("sub/changed.txt").waitFor();
    // The host's own files are there too.
    await dialog.getByRole("textbox", { name: "Filter by path" }).fill("txt");
    assert.deepEqual(await dialog.getByRole("option").locator("span:first-child").allTextContents(), ["mine.txt", "sub/changed.txt", "theirs.txt"]);
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: join(process.env.CLICK_SHOTS, "folders.png") });

    await row("sub/changed.txt").dblclick();
    const diff = page.getByRole("dialog", { name: "sub/changed.txt" });
    await diff.locator(".cm-line", { hasText: "left side" }).waitFor();
    await diff.locator(".cm-line", { hasText: "right side" }).waitFor();
    await diff.getByRole("button", { name: "Close" }).click();
    await diff.waitFor({ state: "detached" });

    // What only the right has cannot be copied there.
    await row("theirs.txt").click();
    assert.ok(await dialog.getByRole("button", { name: "Copy to Right" }).isDisabled());
    await dialog.getByRole("button", { name: "Copy to Left" }).click();
    const confirm = page.getByRole("dialog", { name: "Copy 1 file" });
    await confirm.getByText("No file there is replaced.").waitFor();
    await confirm.getByRole("button", { name: "Copy", exact: true }).click();
    await row("theirs.txt").waitFor({ state: "detached" });
    assert.equal(readFileSync(join(project, "one", "theirs.txt"), "utf8"), "theirs\n");

    await row("mine.txt").click();
    await row("sub/changed.txt").click({ modifiers: ["Shift"] });
    await dialog.getByRole("button", { name: "Copy to Right" }).click();
    const both = page.getByRole("dialog", { name: "Copy 2 files" });
    await both.getByText("1 file there is replaced").waitFor();
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: join(process.env.CLICK_SHOTS, "folders-copy.png") });
    await both.getByRole("button", { name: "Copy", exact: true }).click();
    await dialog.getByText("No files match").waitFor();
    assert.equal(readFileSync(join(other, "sub", "changed.txt"), "utf8"), "left side\n");

    await dialog.getByRole("checkbox", { name: "Include dependencies and build output" }).click();
    await row("build/out.txt").waitFor();
    assert.ok(!existsSync(join(other, "build")));
  } finally {
    await app.close();
  }
});
