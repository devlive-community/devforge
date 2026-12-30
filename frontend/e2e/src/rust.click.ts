// Rust files with the language server, and programs and tests run and debugged from the marks
// beside them, with what is installed on the computer: Cargo and rust-analyzer.
import { execFileSync } from "node:child_process";
import { test } from "node:test";

import type { Page } from "playwright-core";

import { choose, open } from "./app.ts";
import { standIn } from "./lldb.ts";

const FILES = {
  "Cargo.toml": '[package]\nname = "demo"\nversion = "0.1.0"\nedition = "2021"\n',
  "src/main.rs": `fn main() {
    println!("sum {}", demo::shop::total(40, 1) + 2);
}
`,
  "src/lib.rs": "pub mod shop;\n",
  "src/shop.rs": `/// What \`count\` of them cost.
pub fn total(price: u32, count: u32) -> u32 {
    price * count
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multiplies() {
        assert_eq!(total(2, 21), 42);
    }

    #[test]
    fn differs() {
        assert_eq!(total(2, 2), 5, "wanted five");
    }
}
`,
};
const patient = { timeout: 45_000 };

const has = (program: string): boolean => {
  try {
    execFileSync(program, ["--version"], { stdio: "ignore" });
    return true;
  } catch {
    return false;
  }
};
const cargo = has("cargo") ? false : "Rust is not installed";
const analyzer = cargo || (has("rust-analyzer") ? false : "rust-analyzer is not installed");
const scripts = cargo || (process.platform === "win32" ? "Windows does not run the stand-in for LLDB" : false);

async function show(page: Page, name: string): Promise<void> {
  await choose(page, "Navigate", "File…");
  await page.getByRole("dialog").getByRole("textbox").fill(name);
  await page.getByRole("dialog").getByText(name).first().waitFor();
  await page.keyboard.press("Enter");
}

test("a Rust file shows its errors and leads to what it uses", { skip: analyzer }, async () => {
  const app = await open({ ...FILES, "src/lib.rs": "pub mod shop;\npub const WRONG: u32 = \"a\";\n" });
  const { page } = app;
  try {
    await show(page, "lib.rs");
    await page.locator(".cm-lintRange-error:visible").first().waitFor(patient);
    await show(page, "main.rs");
    await page.locator(".cm-line:visible", { hasText: "println" }).getByText("total", { exact: true }).click(patient);
    await page.keyboard.press("F12");
    await page.locator(".cm-line:visible", { hasText: "price * count" }).waitFor(patient);
  } finally {
    await app.close();
  }
});

test("a program runs with Cargo", { skip: cargo }, async () => {
  const app = await open(FILES);
  const { page } = app;
  try {
    await show(page, "main.rs");
    await page.locator(".cm-df-runPlace").first().click(patient);
    await page.getByRole("menuitem", { name: "Run “demo”", exact: true }).click();
    await page.getByText("sum 42").first().waitFor(patient);
  } finally {
    await app.close();
  }
});

test("tests run, and failed ones again", { skip: cargo }, async () => {
  const app = await open(FILES);
  const { page } = app;
  try {
    await show(page, "shop.rs");
    await page.locator(".cm-df-runPlace").first().waitFor(patient);
    await choose(page, "Run", "Run Current File");
    await page.getByText("1 passed, 1 failed, 0 skipped of 2").waitFor(patient);
    await page.getByRole("tree", { name: "Tests" }).getByRole("treeitem", { name: /differs/ }).click();
    await page.getByText("failed: wanted five").first().waitFor();
    await page.getByRole("button", { name: "Run failed tests again" }).click();
    await page.getByText("0 passed, 1 failed, 0 skipped of 1").waitFor(patient);
  } finally {
    await app.close();
  }
});

test("a test is built and given to the debugger", { skip: scripts }, async () => {
  const app = await open(FILES, { settings: { "rust.lldb": standIn() } });
  const { page } = app;
  try {
    await show(page, "shop.rs");
    // The first is that of the module.
    await page.locator(".cm-df-runPlace").nth(1).click(patient);
    await page.getByRole("menuitem", { name: /^Debug “.*multiplies”$/ }).click();
    await page.getByText("1 passed, 0 failed, 0 skipped of 1").waitFor(patient);
    // The session ends with the program.
    await page.getByText("Process finished with exit code 0").first().waitFor(patient);
  } finally {
    await app.close();
  }
});

test("the tests of a folder run from the project view", { skip: cargo }, async () => {
  const app = await open(FILES);
  const { page } = app;
  try {
    await page.getByRole("tree").first().getByText("src", { exact: true }).click({ button: "right" });
    await page.getByRole("menuitem", { name: "Run “src”" }).click();
    await page.getByText("1 passed, 1 failed, 0 skipped of 2").waitFor(patient);
  } finally {
    await app.close();
  }
});

test("tests in a file of their own have marks, and so has the line that brings them in", { skip: cargo }, async () => {
  const app = await open({
    ...FILES,
    "src/lib.rs": "pub mod shop;\npub mod order;\n",
    "src/order.rs": 'pub fn two() -> u32 {\n    2\n}\n\n#[cfg(test)]\n#[path = "order_test.rs"]\nmod tests;\n',
    "src/order_test.rs": "use super::*;\n\n#[test]\nfn is_two() {\n    assert_eq!(two(), 2);\n}\n\n#[test]\nfn is_even() {\n    assert_eq!(two() % 2, 0);\n}\n",
  });
  const { page } = app;
  try {
    await show(page, "order_test.rs");
    await page.locator(".cm-df-runPlace").first().click(patient);
    await page.getByRole("menuitem", { name: "Run “order::tests::is_two”", exact: true }).click();
    await page.getByText("1 passed, 0 failed, 0 skipped of 1").waitFor(patient);
    await show(page, "order.rs");
    await page.locator('.cm-df-runPlace[aria-label="Run “order::tests”"]').click(patient);
    await page.getByRole("menuitem", { name: "Run “order::tests”", exact: true }).click();
    await page.getByText("2 passed, 0 failed, 0 skipped of 2").waitFor(patient);
  } finally {
    await app.close();
  }
});
