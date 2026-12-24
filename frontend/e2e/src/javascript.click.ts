// TypeScript files with their language server, and the scripts of a package.json.
import assert from "node:assert/strict";
import { realpathSync } from "node:fs";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

import { choose, open } from "./app.ts";

// The compiler this repository uses has the language server; the plugin would download it.
const compiler = realpathSync(fileURLToPath(new URL("../../app/node_modules/typescript", import.meta.url)));
const system = `typescript-${process.platform}-${process.arch}`;
const program = join(dirname(compiler), "@typescript", system, "lib", process.platform === "win32" ? "tsc.exe" : "tsc");
const settings = { "javascript.server": program };

const FILES = {
  "tsconfig.json": '{ "compilerOptions": { "strict": true, "noEmit": true, "module": "esnext", "moduleResolution": "bundler", "allowImportingTsExtensions": true } }\n',
  "package.json": `{
  "name": "shop",
  "scripts": {
    "greet": "node greet.mjs"
  }
}
`,
  "greet.mjs": 'console.log("sum " + (40 + 2));\n',
  "total.ts": "export function total(price: number, count: number): number {\n  return price * count;\n}\n",
  "main.tsx": 'import { total } from "./total.ts";\n\nconst sum: string = total(2, 21);\n',
};

test("a TypeScript file shows its errors, completes and leads to what it uses", async () => {
  const app = await open(FILES, { settings });
  const { page } = app;
  const show = async (name: string) => {
    await choose(page, "Navigate", "File…");
    await page.getByRole("dialog").getByRole("textbox").fill(name);
    await page.getByRole("dialog").getByText(name).first().waitFor();
    await page.keyboard.press("Enter");
  };
  try {
    await show("main.tsx");
    const wrong = page.locator(".cm-lintRange-error:visible");
    await wrong.first().waitFor({ timeout: 60_000 });
    assert.equal(await wrong.first().textContent(), "sum");

    // Mended in the text, the error goes without anything else being done.
    await page.locator(".cm-line:visible", { hasText: "const sum" }).getByText("string").dblclick();
    await page.keyboard.type("number");
    await wrong.first().waitFor({ state: "detached", timeout: 30_000 });

    await page.keyboard.press("ControlOrMeta+End");
    await page.keyboard.type("sum.toFi");
    await page.locator(".cm-tooltip-autocomplete").getByText("toFixed").first().waitFor({ timeout: 30_000 });
    await page.keyboard.press("Escape");

    await page.locator(".cm-line:visible", { hasText: "const sum" }).getByText("total").click();
    await page.keyboard.press("F12");
    await page.locator(".cm-line:visible", { hasText: "return price * count" }).waitFor();
  } finally {
    await app.close();
  }
});

test("a script runs from the mark beside it in package.json", async () => {
  const app = await open(FILES, { settings });
  const { page } = app;
  try {
    await page.getByRole("treeitem", { name: "package.json" }).dblclick();
    await page.locator(".cm-df-runPlace").first().click();
    await page.getByRole("menuitem", { name: /^Run “greet”$/ }).click();
    await page.getByText("sum 42").first().waitFor({ timeout: 60_000 });
  } finally {
    await app.close();
  }
});

const TESTS = {
  "package.json": '{ "name": "shop" }\n',
  "sum.test.mjs": `import assert from "node:assert/strict";
import { describe, it } from "node:test";

describe("sum", () => {
  it("adds", () => {
    let total = 40;
    total += 2;
    assert.equal(total, 42);
  });
  it("differs", () => {
    assert.equal(2 + 2, 5);
  });
});
`,
};

test("a file's tests run, and the failed one says why", async () => {
  const app = await open(TESTS, { settings });
  const { page } = app;
  const patient = { timeout: 60_000 };
  try {
    await page.getByRole("treeitem", { name: "sum.test.mjs" }).dblclick();
    await page.locator(".cm-df-runPlace").first().click(patient);
    await page.getByRole("menuitem", { name: /^Run “sum”$/ }).click();
    await page.getByText("1 passed, 1 failed, 0 skipped of 2").waitFor(patient);
    await page.getByRole("tree", { name: "Tests" }).getByRole("treeitem", { name: /differs/ }).click();
    await page.getByText("Expected", { exact: true }).waitFor();
    await page.getByRole("button", { name: "Run failed tests again" }).click();
    await page.getByText("0 passed, 1 failed, 0 skipped of 1").waitFor(patient);
  } finally {
    await app.close();
  }
});

test("a test stops at a breakpoint, steps and goes on", async () => {
  const app = await open(TESTS, { settings });
  const { page } = app;
  const patient = { timeout: 60_000 };
  try {
    await page.getByRole("treeitem", { name: "sum.test.mjs" }).dblclick();
    const line = await page.locator(".cm-line:visible", { hasText: "total += 2;" }).boundingBox();
    const gutter = await page.locator(".cm-df-breakpoints:visible").boundingBox();
    if (!line || !gutter) throw new Error("the line has no place");
    await page.mouse.click(gutter.x + gutter.width / 2, line.y + line.height / 2);
    await page.locator(".cm-df-breakpoint").first().waitFor();
    await page.locator(".cm-df-runPlace").nth(1).click(patient);
    await page.getByRole("menuitem", { name: /^Debug “adds”$/ }).click();
    const variables = page.getByRole("list", { name: "Variables", exact: true });
    await variables.getByText("40", { exact: true }).waitFor(patient);
    await page.getByRole("button", { name: "Step Over" }).first().click();
    await variables.getByText("42", { exact: true }).waitFor(patient);
    await page.getByRole("button", { name: /^Resume/ }).first().click();
    await page.getByRole("button", { name: "Run", exact: true }).last().click();
    await page.getByText("1 passed, 0 failed, 0 skipped of 1").waitFor(patient);
  } finally {
    await app.close();
  }
});
