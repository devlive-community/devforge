// Python files with the language server, and programs and tests run and debugged from the marks
// beside them, with what is installed on the computer: Python 3 with debugpy, and Pyright.
import { execFileSync } from "node:child_process";
import { test } from "node:test";

import type { Page } from "playwright-core";

import { choose, open } from "./app.ts";

const FILES = {
  "main.py": `from shop.order import total


def run():
    sum = total(40, 1)
    sum += 2
    print("sum", sum)


if __name__ == "__main__":
    run()
`,
  "shop/__init__.py": "",
  "shop/order.py": `def total(price: int, count: int) -> int:
    return price * count


wrong: str = total(2, 21)
`,
  "tests/test_order.py": `import unittest

from shop.order import total


class Orders(unittest.TestCase):
    def test_total(self):
        got = total(2, 21)
        self.assertEqual(got, 42)

    def test_differs(self):
        self.assertEqual(total(2, 2), 5)
`,
};
const patient = { timeout: 60_000 };

const has = (program: string, ...args: string[]): boolean => {
  try {
    execFileSync(program, args, { stdio: "ignore" });
    return true;
  } catch {
    return false;
  }
};
const python = has("python3", "-c", "import debugpy") ? false : "python3 with debugpy is not installed";
const pyright = has("pyright", "--version") ? false : "pyright is not installed";

async function show(page: Page, name: string): Promise<void> {
  await choose(page, "Navigate", "File…");
  await page.getByRole("dialog").getByRole("textbox").fill(name);
  await page.getByRole("dialog").getByText(name).first().waitFor();
  await page.keyboard.press("Enter");
}

async function stopAt(page: Page, text: string): Promise<void> {
  const line = await page.locator(".cm-line:visible", { hasText: text }).boundingBox();
  const gutter = await page.locator(".cm-df-breakpoints:visible").boundingBox();
  if (!line || !gutter) throw new Error("the line has no place");
  await page.mouse.click(gutter.x + gutter.width / 2, line.y + line.height / 2);
  await page.locator(".cm-df-breakpoint").first().waitFor();
}

test("a Python file shows its errors, completes and leads to what it uses", { skip: pyright }, async () => {
  const app = await open(FILES);
  const { page } = app;
  try {
    await show(page, "order.py");
    await page.locator(".cm-lintRange-error:visible").first().waitFor(patient);

    await show(page, "main.py");
    await page.locator(".cm-line:visible", { hasText: "sum = total" }).getByText("total", { exact: true }).click(patient);
    await page.keyboard.press("F12");
    await page.locator(".cm-line:visible", { hasText: "return price * count" }).waitFor(patient);
    await page.keyboard.press("ControlOrMeta+End");
    await page.keyboard.type("wrong.uppe");
    await page.locator(".cm-tooltip-autocomplete").getByText("upper").first().waitFor(patient);
    await page.keyboard.press("Escape");
  } finally {
    await app.close();
  }
});

test("a program runs, and stops at a breakpoint", { skip: python }, async () => {
  const app = await open(FILES);
  const { page } = app;
  try {
    await show(page, "main.py");
    await page.locator(".cm-df-runPlace").first().click(patient);
    await page.getByRole("menuitem", { name: /^Run “main.py”$/ }).click();
    await page.getByText("sum 42").first().waitFor(patient);

    await stopAt(page, "sum += 2");
    await page.locator(".cm-df-runPlace").first().click();
    await page.getByRole("menuitem", { name: /^Debug “main.py”$/ }).click();
    const variables = page.getByRole("list", { name: "Variables", exact: true });
    await variables.getByText("40", { exact: true }).waitFor(patient);
    await page.getByRole("button", { name: "Step Over" }).first().click();
    await variables.getByText("42", { exact: true }).waitFor(patient);
    await page.getByRole("button", { name: /^Resume/ }).first().click();
    await variables.waitFor({ state: "detached", ...patient });
  } finally {
    await app.close();
  }
});

test("tests run and are debugged", { skip: python }, async () => {
  const app = await open(FILES);
  const { page } = app;
  try {
    await show(page, "test_order.py");
    await page.locator(".cm-df-runPlace").first().click(patient);
    await page.getByRole("menuitem", { name: /^Run “Orders”$/ }).click();
    await page.getByText("1 passed, 1 failed, 0 skipped of 2").waitFor(patient);
    await page.getByRole("tree", { name: "Tests" }).getByRole("treeitem", { name: /test_differs/ }).click();
    await page.getByText("Expected", { exact: true }).waitFor();
    await page.getByRole("button", { name: "Run failed tests again" }).click();
    await page.getByText("0 passed, 1 failed, 0 skipped of 1").waitFor(patient);

    await stopAt(page, "assertEqual(got");
    await page.locator(".cm-df-runPlace").nth(1).click();
    await page.getByRole("menuitem", { name: /^Debug “Orders.test_total”$/ }).click();
    const variables = page.getByRole("list", { name: "Variables", exact: true });
    await variables.getByText("42", { exact: true }).waitFor(patient);
    await page.getByRole("button", { name: /^Resume/ }).first().click();
    await page.getByRole("button", { name: "Run", exact: true }).last().click();
    await page.getByText("1 passed, 0 failed, 0 skipped of 1").waitFor(patient);
  } finally {
    await app.close();
  }
});
