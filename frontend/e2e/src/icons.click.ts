// Files have icons of their kind, which the user chooses; the editor's menu runs what is there.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { join } from "node:path";
import { test } from "node:test";

import type { Page } from "playwright-core";

import { choose, open } from "./app.ts";

const patient = { timeout: 30_000 };
const python = (() => {
  try {
    execFileSync("python3", ["--version"], { stdio: "ignore" });
    return false;
  } catch {
    return "python3 is not installed";
  }
})();
const shots = process.env.CLICK_SHOTS;
const shot = async (page: Page, name: string) => {
  if (!shots) return;
  await page.waitForTimeout(300);
  await page.screenshot({ path: join(shots, `${name}.png`) });
};
const row = (page: Page, name: string) => page.getByRole("tree").first().getByRole("treeitem").filter({ hasText: name }).first();
const picture = (page: Page, name: string) => row(page, name).locator("img").getAttribute("src");

const FILES = {
  "src/Main.java": "class Main {}\n",
  "docs/a.md": "# A\n",
  "pom.xml": "<project/>\n",
  "a.xml": "<a/>\n",
  "app.ts": "export {};\n",
  "app.d.ts": "export {};\n",
  "main.py": `def helper():\n    pass\n\n\nif __name__ == "__main__":\n    print("hello from main")\n`,
  "test_order.py": `import unittest\n\n\nclass Orders(unittest.TestCase):\n    def test_total(self):\n        self.assertEqual(2 * 21, 42)\n\n    def test_other(self):\n        pass\n`,
  "notes.txt": "nothing to run\n",
  "a.css": "a {\n  \n}\n",
};

test("files show the icon of their kind, until the user wants plain ones", async () => {
  const app = await open(FILES);
  const { page } = app;
  try {
    await row(page, "pom.xml").locator("img").waitFor(patient);
    const [maven, xml, typescript, types] = [await picture(page, "pom.xml"), await picture(page, "a.xml"), await picture(page, "app.ts"), await picture(page, "app.d.ts")];
    assert.equal(new Set([maven, xml, typescript, types]).size, 4);
    // The browser can draw them.
    assert.ok(await row(page, "pom.xml").locator("img").evaluate((image: HTMLImageElement) => image.complete && image.naturalWidth > 0));
    const closed = await picture(page, "src");
    await row(page, "src").dblclick();
    await row(page, "Main.java").waitFor();
    assert.notEqual(await picture(page, "src"), closed);
    await row(page, "app.ts").dblclick();
    await page.getByRole("tab", { name: /app\.ts/ }).locator("img").waitFor();
    await shot(page, "icons-tree");

    await choose(page, "File", "Settings…");
    const dialog = page.getByRole("dialog", { name: "Settings" });
    await dialog.getByRole("button", { name: "Appearance" }).or(dialog.getByRole("treeitem", { name: "Appearance" })).or(dialog.getByRole("tab", { name: "Appearance" })).first().click();
    await dialog.getByRole("combobox").filter({ hasText: "Color" }).click();
    await shot(page, "icons-setting");
    await page.getByRole("option", { name: "Plain" }).click();
    await dialog.getByRole("button", { name: "Close" }).click();
    await row(page, "pom.xml").locator("svg").first().waitFor();
    assert.equal(await row(page, "pom.xml").locator("img").count(), 0);
  } finally {
    await app.close();
  }
});

test("symbols of code have the icons of the chosen set", async () => {
  const app = await open(FILES);
  const { page } = app;
  const symbol = page.locator(".cm-df-completionIcon[data-kind]").first();
  const complete = async () => {
    await page.locator(".cm-content:visible .cm-line").nth(1).click();
    await page.keyboard.press("Control+Space");
    await symbol.waitFor(patient);
  };
  try {
    await row(page, "a.css").dblclick();
    await complete();
    assert.match((await symbol.locator("img").getAttribute("src")) ?? "", /^data:image\/svg/);
    assert.ok(await symbol.locator("img").evaluate((image: HTMLImageElement) => image.complete && image.naturalWidth > 0));
    await shot(page, "icons-symbols");
    await page.keyboard.press("Escape");

    await choose(page, "File", "Settings…");
    const dialog = page.getByRole("dialog", { name: "Settings" });
    await dialog.getByRole("button", { name: "Appearance" }).or(dialog.getByRole("treeitem", { name: "Appearance" })).or(dialog.getByRole("tab", { name: "Appearance" })).first().click();
    await dialog.getByRole("combobox").filter({ hasText: "Color" }).click();
    await page.getByRole("option", { name: "Plain" }).click();
    await dialog.getByRole("button", { name: "Close" }).click();
    await row(page, "a.css").locator("svg").first().waitFor();
    await complete();
    assert.equal(await symbol.locator("img").count(), 0);
    assert.equal(await symbol.locator("svg").count(), 1);
  } finally {
    await app.close();
  }
});

test("the editor's menu runs the test or program at the cursor", { skip: python }, async () => {
  const app = await open(FILES);
  const { page } = app;
  const line = (text: string) => page.locator(".cm-content:visible .cm-line").filter({ hasText: text }).first();
  try {
    await row(page, "test_order.py").dblclick();
    await line("assertEqual").click({ button: "right", ...patient });
    await page.getByRole("menuitem", { name: /^Run “.*test_total.*”/ }).waitFor();
    await page.getByRole("menuitem", { name: /^Debug “/ }).waitFor();
    assert.equal(await page.getByRole("menuitem", { name: /Current File/ }).count(), 0);
    await shot(page, "editor-run-menu");
    await page.keyboard.press("Escape");

    await row(page, "main.py").dblclick();
    await line("hello from main").click({ button: "right" });
    await page.getByRole("menuitem", { name: "Run “main.py”" }).click();
    await page.getByText("hello from main", { exact: true }).last().waitFor(patient);

    // Where nothing runs nothing is offered.
    await row(page, "notes.txt").dblclick();
    await line("nothing to run").click({ button: "right" });
    await page.getByRole("menuitem", { name: /^Paste/ }).first().waitFor();
    assert.equal(await page.getByRole("menuitem", { name: /^Run “/ }).count(), 0);
  } finally {
    await app.close();
  }
});
