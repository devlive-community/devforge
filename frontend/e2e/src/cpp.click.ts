// C++ files with clangd, and programs and tests of CMake run from the marks beside them, with
// what is installed on the computer.
import { execFileSync } from "node:child_process";
import { test } from "node:test";

import type { Page } from "playwright-core";

import { choose, open } from "./app.ts";
import { standIn } from "./lldb.ts";

const FILES = {
  "CMakeLists.txt": `cmake_minimum_required(VERSION 3.15)
project(demo CXX)
enable_testing()
add_executable(app src/main.cpp src/shop.cpp)
target_compile_definitions(app PRIVATE EXTRA=2)
add_executable(checks tests/checks.cpp)
add_test(NAME Cart.Adds COMMAND checks a)
add_test(NAME Cart.Differs COMMAND checks)
`,
  "src/shop.h": "#pragma once\nint total(int price, int count);\n",
  "src/shop.cpp": '#include "shop.h"\nint total(int price, int count) {\n  return price * count;\n}\n',
  "src/main.cpp": `#include "shop.h"
#include <cstdio>

int main() {
  std::printf("sum %d\\n", total(40, 1) + EXTRA);
}
`,
  "tests/checks.cpp": `#include <cstdio>
#define TEST(suite, name) static int suite##name()
TEST(Cart, Adds) { return 0; }
TEST(Cart, Differs) { std::puts("Assertion failed: two"); return 3; }
int main(int argc, char**) { return argc > 1 ? CartAdds() : CartDiffers(); }
`,
  "alone.cpp": '#include <cstdio>\nint main(int argc, char** argv) { std::printf("alone %d\\n", argc); }\n',
  "wrong.cpp": "int wrong = missing;\n",
};
const patient = { timeout: 45_000 };

const has = (program: string, ...args: string[]): boolean => {
  try {
    execFileSync(program, args, { stdio: "ignore" });
    return true;
  } catch {
    return false;
  }
};
const windows = process.platform === "win32" && "the compilers of Windows are not on the PATH";
const compiler = windows || (has("c++", "--version") ? false : "there is no C++ compiler");
const cmake = compiler || (has("cmake", "--version") ? false : "CMake is not installed");
const clangd = compiler || (has("clangd", "--version") ? false : "clangd is not installed");

async function show(page: Page, name: string): Promise<void> {
  await choose(page, "Navigate", "File…");
  await page.getByRole("dialog").getByRole("textbox").fill(name);
  await page.getByRole("dialog").getByText(name).first().waitFor();
  await page.keyboard.press("Enter");
}

test("a C++ file shows its errors and leads to what it uses", { skip: clangd }, async () => {
  const app = await open(FILES);
  const { page } = app;
  try {
    await show(page, "wrong.cpp");
    await page.locator(".cm-lintRange-error:visible").first().waitFor(patient);
    await show(page, "main.cpp");
    await page.locator(".cm-line:visible", { hasText: "printf" }).getByText("total", { exact: true }).click(patient);
    await page.keyboard.press("F12");
    await page.locator(".cm-line:visible", { hasText: "int total(int price, int count)" }).waitFor(patient);
  } finally {
    await app.close();
  }
});

test("a CMake target and a single file run", { skip: cmake }, async () => {
  const app = await open(FILES);
  const { page } = app;
  try {
    await show(page, "main.cpp");
    await page.locator(".cm-df-runPlace").first().click(patient);
    await page.getByRole("menuitem", { name: "Run “main”", exact: true }).click();
    await page.getByText("sum 42").first().waitFor(patient);
    await show(page, "alone.cpp");
    await page.getByTitle("Run “alone”").click(patient);
    await page.getByRole("menuitem", { name: "Run “alone”", exact: true }).click();
    await page.getByText("alone 1").first().waitFor(patient);
  } finally {
    await app.close();
  }
});

test("tests run with CTest, and one is given to the debugger", { skip: cmake }, async () => {
  const app = await open(FILES, { settings: { "cpp.lldb": standIn() } });
  const { page } = app;
  try {
    await show(page, "checks.cpp");
    await page.locator(".cm-df-runPlace").nth(1).click(patient);
    await page.getByRole("menuitem", { name: "Run “Cart.Differs”", exact: true }).click();
    await page.getByText("0 passed, 1 failed, 0 skipped of 1").waitFor(patient);
    await page.getByRole("tree", { name: "Tests" }).getByRole("treeitem", { name: /Cart\.Differs/ }).click();
    await page.getByText("Assertion failed: two").first().waitFor();
    await page.locator(".cm-df-runPlace").first().click();
    await page.getByRole("menuitem", { name: "Debug “Cart.Adds”", exact: true }).click();
    await page.getByText("1 passed, 0 failed, 0 skipped of 1").waitFor(patient);
    // The session ends with the program.
    await page.getByText("Process finished with exit code 0").first().waitFor(patient);
  } finally {
    await app.close();
  }
});
