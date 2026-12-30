// TypeScript files with their language server, and the scripts of a package.json.
import assert from "node:assert/strict";
import { realpathSync } from "node:fs";
import { readFile } from "node:fs/promises";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

import { choose, open } from "./app.ts";
import { model, settings as answering } from "./model.ts";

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
    const method = page.locator(".cm-tooltip-autocomplete li", { hasText: "toFixed" }).first();
    await method.waitFor({ timeout: 30_000 });
    await method.locator("[data-kind=method] > *").waitFor();
    await page.keyboard.press("Escape");

    await page.locator(".cm-line:visible", { hasText: "const sum" }).getByText("total").click();
    await page.keyboard.press("F12");
    await page.locator(".cm-line:visible", { hasText: "return price * count" }).waitFor();
  } finally {
    await app.close();
  }
});

test("the language server says what a file declares, for its structure and the breadcrumbs", async () => {
  const shop = "/** What is sold. */\nexport class Shop {\n  /** Its name. */\n  open(): number {\n    return 1;\n  }\n}\n\nexport function total(): number {\n  return 2;\n}\n";
  const app = await open({ ...FILES, "shop.ts": shop }, { settings });
  const { page } = app;
  try {
    await choose(page, "Navigate", "File…");
    await page.getByRole("dialog").getByRole("textbox").fill("shop.ts");
    await page.getByRole("dialog").getByText("shop.ts").first().waitFor();
    await page.keyboard.press("Enter");
    await page.locator(".cm-line:visible", { hasText: "return 1" }).click();
    const crumbs = page.getByRole("navigation", { name: "Where the cursor is" });
    await crumbs.getByRole("button", { name: "Shop" }).waitFor({ timeout: 60_000 });
    await crumbs.getByRole("button", { name: "open" }).waitFor();

    await choose(page, "Navigate", "File Structure…");
    const structure = page.getByRole("dialog", { name: "File Structure…" });
    const rows = structure.getByRole("option");
    await rows.first().waitFor();
    assert.deepEqual((await rows.allInnerTexts()).map((row) => row.trim()), ["Shop", "open", "total"]);
    // A jump goes to the name, not to the comment before it.
    await rows.filter({ hasText: "Shop" }).click();
    await structure.waitFor({ state: "detached" });
    await page.locator(".cm-activeLine:visible", { hasText: "export class Shop" }).waitFor();

    // What is typed joins it.
    await page.keyboard.press("ControlOrMeta+End");
    await page.keyboard.type("function later() {}");
    await page.locator(".cm-line:visible", { hasText: "function later" }).getByText("later").click();
    await crumbs.getByRole("button", { name: "later" }).waitFor({ timeout: 30_000 });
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

test("a test that passes and fails by turns is marked, with how it ended before", async () => {
  const app = await open(
    {
      "turns.test.mjs": `import { existsSync, rmSync, writeFileSync } from "node:fs";
import { describe, test } from "node:test";

describe("all", () => {
  test("turns", () => {
    if (existsSync("ran")) {
      rmSync("ran");
      throw new Error("this time not");
    }
    writeFileSync("ran", "");
  });
  test("steady", () => {});
});
`,
    },
    { settings },
  );
  const { page } = app;
  const patient = { timeout: 60_000 };
  try {
    await page.getByRole("treeitem", { name: "turns.test.mjs" }).dblclick();
    await page.locator(".cm-df-runPlace").first().waitFor(patient);
    const tree = page.getByRole("tree", { name: "Tests" });
    const ends = page.getByRole("list", { name: "Earlier runs" });
    for (const [at, counted] of ["2 passed, 0 failed", "1 passed, 1 failed", "2 passed, 0 failed"].entries()) {
      if (at === 0) {
        await page.locator(".cm-df-runPlace").first().click();
        await page.getByRole("menuitem", { name: /^Run “all”$/ }).click();
      } else await page.getByRole("button", { name: "Run again", exact: true }).click();
      await page.getByText(`${counted}, 0 skipped of 2`).waitFor(patient);
      if (at < 2) continue;
      await tree.getByRole("img", { name: "Passes and fails by turns" }).waitFor(patient);
    }
    await tree.getByRole("treeitem", { name: /turns/ }).last().click();
    await page.getByText(/^1 of the last 3 runs failed/).waitFor();
    assert.equal(await ends.getByRole("listitem").count(), 3);
    await ends.getByRole("listitem", { name: /^Failed/ }).hover();
    await page.getByRole("tooltip").getByText(/^Failed/).waitFor();
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: join(process.env.CLICK_SHOTS, "test-history.png") });
    await tree.getByRole("treeitem", { name: /steady/ }).click();
    await page.getByText(/^0 of the last 3 runs failed/).waitFor();
    assert.equal(await tree.getByRole("img", { name: "Passes and fails by turns" }).count(), 1);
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

test("the agent debugs a test: it sets a breakpoint, looks at what holds there and steps", async () => {
  const results: string[] = [];
  const calls: [string, (run: number) => object][] = [
    ["set_breakpoints", () => ({ path: "sum.test.mjs", add: [{ line: 7 }] })],
    ["debug_program", () => ({ path: "sum.test.mjs", line: 5 })],
    ["debug_evaluate", (run) => ({ run, expression: "total + 1" })],
    ["debug_step", (run) => ({ run, action: "over" })],
    ["debug_state", (run) => ({ run })],
    ["debug_step", (run) => ({ run, action: "resume" })],
    ["set_breakpoints", () => ({ path: "sum.test.mjs", remove: [7] })],
  ];
  const { server, url } = await model((request) => {
    const told = request.messages.filter((message) => message.role === "tool");
    results.splice(0, results.length, ...told.map((message) => String(message.content)));
    const next = calls[told.length];
    if (!next) return { delta: { role: "assistant", content: "It adds up." }, finish: "stop" };
    const run = Number(/Run (\d+)/.exec(results[1] ?? "")?.[1]);
    const call = { index: 0, id: `c${told.length}`, type: "function", function: { name: next[0], arguments: JSON.stringify(next[1](run)) } };
    return { delta: { role: "assistant", tool_calls: [call] }, finish: "tool_calls" };
  });
  const app = await open(TESTS, { settings: { ...settings, ...answering(url) } });
  const { page } = app;
  try {
    await page.getByRole("treeitem", { name: "sum.test.mjs" }).dblclick();
    await page.getByRole("button", { name: "AI Agent", exact: true }).click();
    const window = page.getByRole("region", { name: "AI Agent", exact: true });
    const box = window.getByRole("textbox", { name: "Task" });
    await box.fill("Why does it fail?");
    await box.press("Enter");
    for (const name of ["set_breakpoints", "debug_program", "debug_evaluate"]) {
      await window.getByRole("button", { name: `Approve all ${name} calls` }).click({ timeout: 60_000 });
      if (name === "set_breakpoints") await page.locator(".cm-df-breakpoint").first().waitFor();
    }
    await window.getByRole("button", { name: "Approve all debug_step calls" }).waitFor({ timeout: 60_000 });
    await window.getByRole("button", { name: "Approve all debug_step calls" }).click();
    await window.getByText("It adds up.").waitFor({ timeout: 60_000 });
    assert.match(results[1] ?? "", /stopped \(breakpoint\)[\s\S]*sum\.test\.mjs:7[\s\S]*total: number = 40/);
    assert.match(results[2] ?? "", /= 41/);
    assert.match(results[4] ?? "", /sum\.test\.mjs:8[\s\S]*total: number = 42/);
    assert.match(results[5] ?? "", /ended with exit code 0/);
    assert.equal(results[6], "sum.test.mjs has no breakpoints.");
    await page.locator(".cm-df-breakpoint").first().waitFor({ state: "detached" });
  } finally {
    await app.close();
    server.close();
  }
});

test("imports follow a file and a folder renamed in the project view", async () => {
  const files = {
    ...FILES,
    "main.tsx": 'import { total } from "./lib/total.ts";\n\nexport const sum = total(2, 21);\n',
    "lib/total.ts": 'import { rate } from "../rate.ts";\n\nexport const total = (price: number, count: number) => price * count * rate;\n',
    "rate.ts": "export const rate = 1;\n",
  };
  const app = await open(files, { settings });
  const { page, project } = app;
  const read = (path: string) => readFile(join(project, path), "utf8");
  const rename = async (name: string, to: string) => {
    await page.getByRole("tree").first().getByText(name, { exact: true }).click({ button: "right" });
    await page.getByRole("menuitem", { name: "Rename…" }).click();
    const dialog = page.getByRole("dialog", { name: `Rename ${name}` });
    await dialog.getByRole("textbox", { name: "Name" }).fill(to);
    await dialog.getByRole("button", { name: "Rename", exact: true }).click();
    await dialog.waitFor({ state: "detached", timeout: 60_000 });
  };
  try {
    await rename("rate.ts", "tax.ts");
    await page.getByRole("treeitem", { name: "tax.ts" }).waitFor();
    assert.match(await read("lib/total.ts"), /from "\.\.\/tax(\.ts)?"/);
    await rename("lib", "sums");
    await page.getByRole("treeitem", { name: "sums" }).waitFor();
    assert.match(await read("main.tsx"), /from "\.\/sums\/total(\.ts)?"/);
    assert.match(await read("sums/total.ts"), /from "\.\.\/tax(\.ts)?"/);
  } finally {
    await app.close();
  }
});
