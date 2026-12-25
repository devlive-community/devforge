// Go files with the language server, and programs and tests run and debugged from the marks
// beside them, with what is installed on the computer: Go, gopls and Delve.
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

import type { Page } from "playwright-core";

import { choose, open } from "./app.ts";

const FILES = {
  "go.mod": "module example.com/demo\n\ngo 1.21\n",
  "main.go": `package main

import (
	"fmt"

	"example.com/demo/shop"
)

func main() {
	sum := shop.Total(40, 1)
	sum += 2
	fmt.Println("sum", sum)
}
`,
  "shop/order.go": `package shop

import "strings"

// Total is what count of them cost.
func Total(price, count int) int {
	return price * count
}

var wrong string = strings.ToUpper(42)
`,
  "shop/order_test.go": "package shop\n",
};
// Without the mistake that shows the language server's problems.
const GOOD = {
  ...FILES,
  "shop/order.go": FILES["shop/order.go"].replace("42", '"a"'),
  "shop/order_test.go": `package shop

import "testing"

func TestTotal(t *testing.T) {
	got := Total(2, 21)
	if got != 42 {
		t.Errorf("got %d", got)
	}
}

func TestMany(t *testing.T) {
	t.Run("of nothing", func(t *testing.T) {})
	t.Run("differs", func(t *testing.T) {
		t.Errorf("wanted 5, got %d", Total(2, 2))
	})
}
`,
};
const patient = { timeout: 90_000 };

const has = (program: string, ...args: string[]): boolean => {
  const own = join(homedir(), "go", "bin", program);
  try {
    execFileSync(existsSync(own) ? own : program, args, { stdio: "ignore" });
    return true;
  } catch {
    return false;
  }
};
const go = has("go", "version") ? false : "Go is not installed";
const gopls = go || (has("gopls", "version") ? false : "gopls is not installed");
const delve = go || (has("dlv", "version") ? false : "Delve is not installed");
// macOS asks the user for a password before one program may debug another, unless this is on.
const allowed = (): boolean =>
  process.platform !== "darwin" || execFileSync("DevToolsSecurity", ["-status"], { encoding: "utf8" }).includes("enabled");
const debug = delve || (allowed() ? false : "macOS does not let programs be debugged: its developer mode is off");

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

test("a Go file shows its errors, completes and leads to what it uses", { skip: gopls }, async () => {
  const app = await open(FILES);
  const { page } = app;
  try {
    await show(page, "order.go");
    await page.locator(".cm-lintRange-error:visible").first().waitFor(patient);

    await show(page, "main.go");
    await page.locator(".cm-line:visible", { hasText: "sum := " }).getByText("Total", { exact: true }).click(patient);
    await page.keyboard.press("F12");
    await page.locator(".cm-line:visible", { hasText: "return price * count" }).waitFor(patient);
    await page.keyboard.press("ControlOrMeta+End");
    await page.keyboard.type("var other = strings.ToUpp");
    await page.locator(".cm-tooltip-autocomplete").getByText("ToUpper", { exact: true }).first().waitFor(patient);
    await page.keyboard.press("Escape");
  } finally {
    await app.close();
  }
});

test("a program runs", { skip: go }, async () => {
  const app = await open(GOOD);
  const { page } = app;
  try {
    await show(page, "main.go");
    await page.locator(".cm-df-runPlace").first().click(patient);
    await page.getByRole("menuitem", { name: /^Run “/ }).click();
    await page.getByText("sum 42").first().waitFor(patient);
  } finally {
    await app.close();
  }
});

test("a program stops at a breakpoint", { skip: debug }, async () => {
  const app = await open(GOOD);
  const { page } = app;
  try {
    await show(page, "main.go");
    await page.locator(".cm-df-runPlace").first().waitFor(patient);
    await stopAt(page, "sum += 2");
    await page.locator(".cm-df-runPlace").first().click();
    await page.getByRole("menuitem", { name: /^Debug “/ }).click();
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

test("tests run, and failed ones again", { skip: go }, async () => {
  const app = await open(GOOD);
  const { page } = app;
  try {
    await show(page, "order_test.go");
    await page.locator(".cm-df-runPlace").nth(1).click(patient);
    await page.getByRole("menuitem", { name: /^Run “TestMany”$/ }).click();
    await page.getByText("1 passed, 1 failed, 0 skipped of 2").waitFor(patient);
    await page.getByRole("tree", { name: "Tests" }).getByRole("treeitem", { name: /differs/ }).click();
    await page.getByText("wanted 5, got 4").first().waitFor();
    await page.getByRole("button", { name: "Run failed tests again" }).click();
    await page.getByText("0 passed, 1 failed, 0 skipped of 1").waitFor(patient);
  } finally {
    await app.close();
  }
});

test("a test stops at a breakpoint", { skip: debug }, async () => {
  const app = await open(GOOD);
  const { page } = app;
  try {
    await show(page, "order_test.go");
    await page.locator(".cm-df-runPlace").first().waitFor(patient);
    await stopAt(page, "if got != 42");
    await page.locator(".cm-df-runPlace").first().click();
    await page.getByRole("menuitem", { name: /^Debug “TestTotal”$/ }).click();
    const variables = page.getByRole("list", { name: "Variables", exact: true });
    await variables.getByText("42", { exact: true }).waitFor(patient);
    await page.getByRole("button", { name: /^Resume/ }).first().click();
    await page.getByRole("button", { name: "Run", exact: true }).last().click();
    await page.getByText("1 passed, 0 failed, 0 skipped of 1").waitFor(patient);
  } finally {
    await app.close();
  }
});
