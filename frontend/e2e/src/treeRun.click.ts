// Programs, tests and folders of tests run from the project view's menu.
import { execFileSync } from "node:child_process";
import { join } from "node:path";
import { test } from "node:test";

import type { Page } from "playwright-core";

import { open } from "./app.ts";

const FILES = {
  "main.py": `print("hello from main")\n\nif __name__ == "__main__":\n    print("done")\n`,
  "notes.txt": "nothing to run\n",
  "tests/unit/test_order.py": `import unittest


class Orders(unittest.TestCase):
    def test_total(self):
        self.assertEqual(2 * 21, 42)
`,
  "tests/unit/test_price.py": `import unittest


class Prices(unittest.TestCase):
    def test_price(self):
        self.assertEqual(1, 1)
`,
  "tests/test_not_here.py": `import unittest


class Above(unittest.TestCase):
    def test_above(self):
        pass
`,
};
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
  if (shots) await page.screenshot({ path: join(shots, `${name}.png`) });
};
const row = (page: Page, name: string) => page.getByRole("tree").first().getByText(name, { exact: true });

test("what a file or folder has is run from the project view", { skip: python }, async () => {
  const app = await open(FILES);
  const { page } = app;
  try {
    await row(page, "main.py").click({ button: "right" });
    await page.getByRole("menuitem", { name: "Run “main.py”" }).waitFor();
    await shot(page, "tree-run-file");
    await page.getByRole("menuitem", { name: "Run “main.py”" }).click();
    await page.getByText("hello from main").first().waitFor(patient);

    await row(page, "notes.txt").click({ button: "right" });
    await page.getByRole("menuitem", { name: "Rename…" }).waitFor();
    if ((await page.getByRole("menuitem", { name: /^Run “/ }).count()) > 0) throw new Error("a text can be run");
    await page.keyboard.press("Escape");

    await row(page, "tests").dblclick();
    await row(page, "unit").click({ button: "right" });
    await page.getByRole("menuitem", { name: "Run “tests/unit”" }).click();
    await page.getByRole("treeitem", { name: /test_total/ }).waitFor(patient);
    await page.getByRole("treeitem", { name: /test_price/ }).waitFor(patient);
    if ((await page.getByRole("treeitem", { name: /test_above/ }).count()) > 0) throw new Error("a test above the folder ran");
    await shot(page, "tree-run-folder");
  } finally {
    await app.close();
  }
});

test("without an SDK nothing starts and a dialog leads to where one is chosen", async () => {
  const app = await open(FILES, { settings: { "python.interpreter": "/nowhere/python3" } });
  const { page } = app;
  try {
    await row(page, "main.py").click({ button: "right" });
    await page.getByRole("menuitem", { name: "Run “main.py”" }).click();
    const dialog = page.getByRole("dialog", { name: "No SDK to run with" });
    await dialog.getByText("/nowhere/python3").waitFor(patient);
    await shot(page, "no-sdk");
    await dialog.getByRole("button", { name: "Choose an SDK…" }).click();
    await page.getByRole("tab", { name: /Python/, selected: true }).waitFor(patient);
    // Those of this computer are looked for at once.
    if (!python) await page.getByText("No Python yet", { exact: false }).waitFor({ state: "hidden", ...patient });
    await shot(page, "no-sdk-settings");
  } finally {
    await app.close();
  }
});
