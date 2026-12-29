// The project's tree: names longer than its window.
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

import { open } from "./app.ts";

test("a long name is shown whole, scrolled sideways", async () => {
  const name = `UserNotifySettingsControllerIntegration${"WithAVeryLongName".repeat(5)}Test.java`;
  const app = await open({ [name]: "class A {}\n", "b.txt": "b\n" });
  const { page } = app;
  try {
    const row = page.getByRole("treeitem", { name });
    await row.waitFor({ timeout: 30_000 });
    const sizes = await row.evaluate((element) => {
      const tree = element.closest('[role="tree"]');
      const label = [...element.querySelectorAll("span")].find((span) => span.textContent?.endsWith("Test.java") && span.children.length === 0);
      let scroller: Element | null = element;
      while (scroller && scroller.scrollWidth <= scroller.clientWidth) scroller = scroller.parentElement;
      const cut = label ? label.scrollWidth > label.clientWidth + 1 && getComputedStyle(label).overflow !== "visible" : true;
      if (scroller) scroller.scrollLeft = 200;
      return { cut, scrolled: scroller?.scrollLeft, scrolls: scroller !== null && (tree === scroller || tree?.contains(scroller) || scroller.contains(tree)) };
    });
    assert.deepEqual(sizes, { cut: false, scrolled: 200, scrolls: true });
    // The other rows are as wide, so that the one chosen is marked over the whole width.
    const [long, short] = await Promise.all([row.boundingBox(), page.getByRole("treeitem", { name: "b.txt" }).boundingBox()]);
    assert.ok(long && short && Math.abs(long.width - short.width) < 2, `${long?.width} and ${short?.width}`);
    if (process.env["CLICK_SHOTS"]) await page.screenshot({ path: join(process.env["CLICK_SHOTS"], "tree.png") });
  } finally {
    await app.close();
  }
});

test("short names need no scrolling after the window was wide", async () => {
  const app = await open({ "a.txt": "a\n", "b.txt": "b\n" });
  const { page } = app;
  try {
    const row = page.getByRole("treeitem", { name: "a.txt" });
    await row.waitFor({ timeout: 30_000 });
    const edge = page.getByRole("separator").first();
    const drag = async (by: number) => {
      const box = await edge.boundingBox();
      assert.ok(box);
      const [x, y] = [box.x + box.width / 2, box.y + box.height / 2];
      await page.mouse.move(x, y);
      await page.mouse.down();
      await page.mouse.move(x + by, y, { steps: 5 });
      await page.mouse.up();
      await page.waitForTimeout(300);
      return (await row.boundingBox())?.width ?? 0;
    };
    const wide = await drag(200);
    const narrow = await drag(-150);
    assert.ok(Math.abs(wide - narrow - 150) < 3, `${wide} and then ${narrow}`);
  } finally {
    await app.close();
  }
});

const MOD = process.platform === "darwin" ? "Meta" : "Control";

test("several files are selected, copied, cut, pasted and deleted together", async () => {
  const app = await open({ "docs/readme.md": "# docs\n", "a.txt": "a\n", "b.txt": "b\n", "c.txt": "c\n", "d.txt": "d\n" });
  const { page } = app;
  const row = (name: string) => page.getByRole("treeitem").filter({ hasText: new RegExp(`^${name.replace(".", "\\.")}$`) });
  const there = (path: string) => existsSync(join(app.project, path));
  const selected = () => page.getByRole("tree").locator('[aria-selected="true"]').allTextContents();
  const until = async (what: string, done: () => boolean) => {
    for (const end = Date.now() + 10_000; !done(); await page.waitForTimeout(50)) assert.ok(Date.now() < end, what);
  };
  try {
    await row("a.txt").waitFor({ timeout: 30_000 });
    await row("a.txt").click();
    await row("c.txt").click({ modifiers: ["Shift"] });
    assert.deepEqual(await selected(), ["a.txt", "b.txt", "c.txt"]);
    await row("b.txt").click({ modifiers: [MOD] });
    assert.deepEqual(await selected(), ["a.txt", "c.txt"]);

    await page.keyboard.press(`${MOD}+c`);
    await row("docs").click();
    await page.keyboard.press(`${MOD}+v`);
    await until("both are copied", () => there("docs/a.txt") && there("docs/c.txt"));
    assert.ok(there("a.txt") && !there("docs/b.txt"));

    // Beside itself a copy gets a name of its own, and is shown.
    await row("a.txt").last().click();
    await page.keyboard.press(`${MOD}+c`);
    await page.keyboard.press(`${MOD}+v`);
    await until("the copy is there", () => there("a-copy.txt"));
    assert.equal(readFileSync(join(app.project, "a-copy.txt"), "utf8"), "a\n");
    await page.getByRole("tab", { name: /a-copy\.txt/ }).waitFor();
    // Its row moves those below, and its editor takes the focus.
    await row("a-copy.txt").waitFor();
    await page.locator(".cm-editor.cm-focused").waitFor();

    await row("d.txt").click();
    await page.keyboard.press(`${MOD}+x`);
    await row("docs").click();
    await page.keyboard.press(`${MOD}+v`);
    await until("it moved", () => there("docs/d.txt") && !there("d.txt"));

    // The menu acts on all that is selected, and asks once for all.
    await row("b.txt").click();
    await page.keyboard.press("Shift+ArrowDown");
    await page.getByRole("treeitem", { selected: true }).nth(1).waitFor();
    assert.deepEqual(await selected(), ["b.txt", "c.txt"]);
    await row("b.txt").click({ button: "right" });
    assert.equal(await page.getByRole("menuitem", { name: "Rename…" }).count(), 0);
    if (process.env["CLICK_SHOTS"]) await page.screenshot({ path: join(process.env["CLICK_SHOTS"], "tree-several.png") });
    await page.getByRole("menuitem", { name: "Delete…" }).click();
    await page.getByText("Delete 2 items?").waitFor();
    await page.getByRole("button", { name: "Move to Trash" }).click();
    await until("both are gone", () => !there("b.txt") && !there("c.txt"));
  } finally {
    await app.close();
  }
});

test("a file shown by a single click leaves the keys to the tree", async () => {
  const app = await open({ "a.txt": "a\n", "b.txt": "b\n", "c.txt": "c\n" });
  const { page } = app;
  const row = (name: string) => page.getByRole("treeitem", { name, exact: true });
  const chosen = () => page.getByRole("tree").locator('[aria-selected="true"]').allTextContents();
  try {
    await row("a.txt").waitFor({ timeout: 30_000 });
    // Another editor had the focus before.
    await row("a.txt").dblclick();
    await page.locator(".cm-editor.cm-focused").waitFor();
    await row("b.txt").click();
    await page.locator(".cm-line:visible", { hasText: /^b$/ }).waitFor();
    // Long enough for an editor to take it.
    await page.waitForTimeout(500);
    await page.keyboard.press("Shift+ArrowDown");
    await page.getByRole("treeitem", { selected: true }).nth(1).waitFor();
    assert.deepEqual(await chosen(), ["b.txt", "c.txt"]);
    // Opened for good, it takes the keys.
    await row("c.txt").dblclick();
    await page.locator(".cm-editor.cm-focused .cm-line", { hasText: /^c$/ }).waitFor();
  } finally {
    await app.close();
  }
});
