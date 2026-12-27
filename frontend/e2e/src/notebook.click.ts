import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

import type { Page } from "playwright-core";

import { choose, open } from "./app.ts";

const cell = (id: string, type: string, source: string) => ({
  cell_type: type,
  id,
  metadata: {},
  source: [source],
  ...(type === "code" ? { execution_count: null, outputs: [] } : {}),
});
const notebook = (...cells: object[]) => `${JSON.stringify({ cells, metadata: {}, nbformat: 4, nbformat_minor: 5 }, null, 1)}\n`;

const codeCell = (page: Page, number: number) => page.getByRole("region", { name: `Code cell ${number}`, exact: true });
const saved = (project: string) => JSON.parse(readFileSync(join(project, "a.ipynb"), "utf8")) as { cells: { source: string[]; cell_type: string; outputs?: { text?: string[] }[] }[] };

async function show(page: Page) {
  await page.getByRole("treeitem", { name: "a.ipynb" }).dblclick();
  await page.getByRole("toolbar", { name: "Notebook" }).waitFor({ timeout: 15_000 });
}

test("a notebook is edited as cells, and its text stays that of Jupyter", async () => {
  const text = notebook(cell("aa", "markdown", "# A *title*"), cell("bb", "code", "x = 1"));
  const app = await open({ "a.ipynb": text });
  const { page, project } = app;
  try {
    await show(page);
    await page.getByRole("heading", { name: "A title" }).waitFor();
    await codeCell(page, 2).getByRole("textbox").click();
    await page.keyboard.press("End");
    await page.keyboard.type("0");
    await page.getByRole("button", { name: "Markdown", exact: true }).click();
    await page.getByRole("region", { name: "Markdown cell 3" }).getByRole("textbox").waitFor();
    await page.keyboard.type("some **bold**");
    await page.keyboard.press("Control+Enter");
    await page.locator("strong", { hasText: "bold" }).waitFor();
    await page.getByRole("button", { name: "Move up" }).click();
    await page.getByRole("region", { name: "Markdown cell 2" }).waitFor();

    // Its text, and back.
    await page.getByRole("tab", { name: "Text", exact: true }).click();
    await page.locator(".cm-content", { hasText: '"x = 10"' }).waitFor();
    await page.getByRole("tab", { name: "Notebook", exact: true }).click();
    await codeCell(page, 3).waitFor();

    await choose(page, "File", "Save All");
    const wanted = ["# A *title*", "some **bold**", "x = 10"];
    for (const until = Date.now() + 5000; Date.now() < until && saved(project).cells.length < 3; ) await page.waitForTimeout(50);
    assert.deepEqual(saved(project).cells.map(({ source }) => source.join("")), wanted);
    const now = readFileSync(join(project, "a.ipynb"), "utf8");
    assert.ok(now.startsWith(text.slice(0, text.indexOf("  {\n", text.indexOf("aa")))), "the first cell is as it was");

    // Undoing goes back over what was done to cells.
    await choose(page, "Edit", "Undo");
    await page.getByRole("region", { name: "Markdown cell 3" }).waitFor();
  } finally {
    await app.close();
  }
});

test("cells run in the kernel there is", async (t) => {
  const table = "from IPython.display import HTML\nHTML('<table><tr><td>in a table</td></tr></table><script>document.body.innerHTML=1</script>')";
  const app = await open({
    "a.ipynb": notebook(
      cell("aa", "code", "import time\nfor i in range(3):\n    print(i)\n    time.sleep(0.1)"),
      cell("bb", "code", "name = input('Who? ')\nprint('Hello ' + name)"),
      cell("cc", "code", table),
      cell("dd", "code", "1/0"),
      cell("ee", "code", "print('never')"),
    ),
  });
  const { page, project } = app;
  try {
    await show(page);
    const kernel = page.getByRole("combobox", { name: "Kernel" });
    await page.waitForFunction(() => !document.querySelector('[role=combobox][aria-label="Kernel"][disabled]'), null, { timeout: 60_000 });
    const chosen = (await kernel.textContent()) ?? "";
    if (chosen.includes("cannot run") || chosen.includes("No kernel")) return t.skip("no kernel on this computer");

    await page.getByRole("button", { name: "Run all cells" }).click();
    const output = (n: number) => page.getByRole("group", { name: `Output of cell ${n}`, exact: true });
    const answer = page.getByRole("textbox", { name: "Who?" });
    await answer.waitFor({ timeout: 60_000 });
    await answer.fill("me");
    await answer.press("Enter");
    await output(2).getByText("Hello me").waitFor();
    assert.match((await output(1).textContent()) ?? "", /0\s*1\s*2/);
    await output(4).getByText("ZeroDivisionError").first().waitFor();
    // Scripts would have emptied it, or are told of.
    await output(3).frameLocator("iframe").getByText("in a table").waitFor();
    await output(3).getByText("Scripts of notebooks are not run").waitFor();
    assert.equal(await output(5).count(), 0, "what follows a failure does not run");

    // The kernel lives on while the text is shown, and is told to stop.
    await page.getByRole("tab", { name: "Text", exact: true }).click();
    await page.getByRole("tab", { name: "Notebook", exact: true }).click();
    await codeCell(page, 5).getByRole("textbox").click();
    await page.keyboard.press("ControlOrMeta+a");
    await page.keyboard.type("print(name * 2)");
    await page.keyboard.press("Shift+Enter");
    await output(5).getByText("meme").waitFor();
    await codeCell(page, 6).getByRole("textbox").waitFor();
    await page.keyboard.type("while True: pass");
    await codeCell(page, 6).getByRole("button", { name: "Run cell" }).click();
    await page.getByRole("status").getByText("Running", { exact: true }).waitFor();
    await codeCell(page, 6).getByRole("button", { name: "Interrupt" }).click();
    await output(6).getByText("KeyboardInterrupt").first().waitFor();

    await choose(page, "File", "Save All");
    for (const until = Date.now() + 5000; Date.now() < until && saved(project).cells.length < 6; ) await page.waitForTimeout(50);
    assert.deepEqual(saved(project).cells[1]?.outputs?.[0]?.text, ["Who? me\n", "Hello me\n"]);
    await page.getByRole("button", { name: "Shut the kernel down" }).click();
    await page.getByRole("status").getByText("Not started").waitFor();
  } finally {
    await app.close();
  }
});

test("mistakes are marked, names lead to their definitions, and variables and exports show the rest", async (t) => {
  const app = await open({
    "a.ipynb": notebook(cell("aa", "markdown", "# Title"), cell("bb", "code", "def helper(a):\n    return a * 2"), cell("cc", "code", "total = helper(21)\nprint(totl)")),
  });
  const { page, project } = app;
  try {
    await show(page);
    await page.waitForFunction(() => !document.querySelector('[role=combobox][aria-label="Kernel"][disabled]'), null, { timeout: 60_000 });
    const chosen = (await page.getByRole("combobox", { name: "Kernel" }).textContent()) ?? "";
    if (chosen.includes("cannot run") || chosen.includes("No kernel")) return t.skip("no kernel on this computer");

    // Found without running anything.
    const wrong = codeCell(page, 3).locator(".cm-lintRange-warning");
    await wrong.waitFor({ timeout: 30_000 });
    assert.equal(await wrong.textContent(), "totl");
    await page.getByRole("button", { name: "1 problems" }).click();
    await page.keyboard.type("total");
    await wrong.waitFor({ state: "detached" });
    await page.getByRole("button", { name: "1 problems" }).waitFor({ state: "detached" });

    const selected = () => page.evaluate(() => getSelection()?.toString());
    await codeCell(page, 3).getByText("helper").first().click();
    await page.keyboard.press("F12");
    await page.waitForFunction(() => document.activeElement?.closest("section")?.getAttribute("aria-label") === "Code cell 2");
    assert.equal(await selected(), "helper");

    await page.getByRole("button", { name: "Variables" }).click();
    const variables = page.getByRole("complementary", { name: "Variables" });
    await variables.getByText("Run a cell to see its variables").waitFor();
    await page.getByRole("button", { name: "Run all cells" }).click();
    await variables.getByRole("row", { name: "total int 42" }).waitFor({ timeout: 60_000 });

    await page.getByRole("button", { name: "Export", exact: true }).click();
    await page.getByRole("button", { name: "As Markdown with outputs…" }).click();
    const told = (await page.getByText(/^Exported to /).innerText()).slice("Exported to ".length);
    assert.match(readFileSync(told, "utf8"), /^# Title\n\n```python\ndef helper[\s\S]*```text\n42\n```\n$/);
    assert.ok(!told.startsWith(project));
  } finally {
    await app.close();
  }
});
