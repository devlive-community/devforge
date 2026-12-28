import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

import type { Page } from "playwright-core";

import { choose, open } from "./app.ts";

const TEXT = 'name,size,note\r\n"Ann",10,"a, b"\r\nBob,9,\r\nCem,100,"say ""x"""\r\n';

const cell = (page: Page, name: string) => page.getByRole("gridcell", { name, exact: true });
/** What the first cells of the rows shown say. */
const first = (page: Page) => page.locator('[role=gridcell][aria-colindex="1"]').allTextContents();

async function show(page: Page, name: string) {
  await page.getByRole("treeitem", { name }).dblclick();
  await page.getByRole("grid", { name }).waitFor({ timeout: 15_000 });
}

/** Waits until the file on disk is `wanted`. */
async function saved(page: Page, path: string, wanted: string) {
  await choose(page, "File", "Save All");
  for (const until = Date.now() + 5000; Date.now() < until && readFileSync(path, "utf8") !== wanted; ) await page.waitForTimeout(50);
  assert.equal(readFileSync(path, "utf8"), wanted);
}

test("cells are edited, and all others stay as they are in the file", async () => {
  const app = await open({ "a.csv": TEXT });
  const { page, project } = app;
  const path = join(project, "a.csv");
  try {
    await show(page, "a.csv");
    await page.getByText("3 rows, 3 columns").waitFor();
    await cell(page, "Bob").click();
    // Typing takes the place of what is there; Enter goes on below, F2 changes what is there.
    await page.keyboard.type("Bo;b, jr");
    await page.keyboard.press("Enter");
    await page.keyboard.press("F2");
    await page.keyboard.type("il");
    await page.keyboard.press("Tab");
    await page.keyboard.type("7");
    await page.keyboard.press("Escape");
    await cell(page, "Cemil").waitFor();
    const edited = TEXT.replace("Bob", '"Bo;b, jr"').replace("Cem", "Cemil");
    await saved(page, path, edited);

    await choose(page, "Edit", "Undo");
    await cell(page, "Cem").waitFor();
    await choose(page, "Edit", "Undo");
    await cell(page, "Bob").waitFor();
    await saved(page, path, TEXT);

    // The name of a column.
    await page.getByRole("columnheader", { name: "size" }).dblclick({ position: { x: 10, y: 10 } });
    await page.keyboard.type("0");
    await page.keyboard.press("Enter");
    await page.getByRole("columnheader", { name: "size0" }).waitFor();
    await saved(page, path, TEXT.replace("size", "size0"));
  } finally {
    await app.close();
  }
});

test("rows are sorted and filtered without changing the file", async () => {
  const app = await open({ "a.csv": TEXT });
  const { page, project } = app;
  try {
    await show(page, "a.csv");
    const sort = page.getByRole("button", { name: "Sort by size" });
    await sort.click();
    await page.locator('[role=columnheader][aria-sort="ascending"]').waitFor();
    assert.deepEqual(await first(page), ["Bob", "Ann", "Cem"]);
    await sort.click();
    await page.locator('[role=columnheader][aria-sort="descending"]').waitFor();
    assert.deepEqual(await first(page), ["Cem", "Ann", "Bob"]);
    // A changed cell leaves its row in place, and changes the right line of the file.
    await cell(page, "100").click();
    await page.keyboard.type("1");
    await page.keyboard.press("Enter");
    await cell(page, "1").waitFor();
    assert.deepEqual(await first(page), ["Cem", "Ann", "Bob"]);
    await page.getByRole("searchbox", { name: "Filter rows" }).fill("bo");
    await page.getByText("1 of 3 rows").waitFor();
    assert.deepEqual(await first(page), ["Bob"]);
    await saved(page, join(project, "a.csv"), TEXT.replace("100", "1"));
  } finally {
    await app.close();
  }
});

test("rows and columns are added, deleted, copied and pasted", async () => {
  const app = await open({ "a.csv": "a;b\n1;2\n3;4\n", "b.tsv": "" });
  const { page, project } = app;
  const path = join(project, "a.csv");
  const pick = async (at: string, item: string) => {
    await cell(page, at).click({ button: "right" });
    await page.getByRole("menuitem", { name: item, exact: true }).click();
  };
  try {
    await show(page, "a.csv");
    await pick("1", "Insert Row Below");
    await page.keyboard.type("x");
    await page.keyboard.press("Tab");
    await page.keyboard.type("y");
    await page.keyboard.press("Enter");
    await pick("y", "Insert Column Right");
    await page.getByText("3 rows, 3 columns").waitFor();
    await saved(page, path, "a;b;\n1;2;\nx;y;\n3;4;\n");
    await pick("1", "Delete Rows");
    await page.getByText("2 rows, 3 columns").waitFor();

    // Two cells, put one further down: the table grows by a row.
    await cell(page, "x").click();
    await page.keyboard.press("Shift+ArrowRight");
    await choose(page, "Edit", "Copy");
    await cell(page, "3").click();
    await page.keyboard.press("ArrowDown");
    await page.evaluate(() => {
      const data = new DataTransfer();
      data.setData("text/plain", "5\t6\n7\t8\n");
      document.activeElement?.dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }));
    });
    await page.getByText("3 rows, 3 columns").waitFor();
    await saved(page, path, "a;b;\nx;y;\n5;6;\n7;8;\n");

    await page.getByRole("treeitem", { name: "b.tsv" }).dblclick();
    await page.getByText("The file is empty").waitFor();
  } finally {
    await app.close();
  }
});

test("a long table shows the rows in view only", async () => {
  const lines = Array.from({ length: 50_000 }, (_, n) => `${n + 1},row ${n + 1}`);
  lines[30_000] = "30001";
  const app = await open({ "a.csv": `id,text\n${lines.join("\n")}\n` });
  const { page } = app;
  try {
    await show(page, "a.csv");
    await page.getByRole("button", { name: "1 uneven row" }).click();
    await cell(page, "30001").waitFor();
    assert.ok((await page.getByRole("gridcell").count()) < 300);
    await page.keyboard.press("ControlOrMeta+End");
    await cell(page, "row 50000").waitFor();
  } finally {
    await app.close();
  }
});

test("chosen numbers are added up, and cells are copied as Markdown", async () => {
  const app = await open({ "a.csv": "name,size,price\nAnn,10,0.1\nBob,9,0.2\nCem|x,100,\n" });
  const { page } = app;
  try {
    await show(page, "a.csv");
    const chosen = page.getByRole("group", { name: "Chosen cells" });
    await cell(page, "10").click();
    assert.equal(await chosen.textContent(), "");
    await cell(page, "0.2").click({ modifiers: ["Shift"] });
    await chosen.getByText("Sum 19.3", { exact: true }).waitFor();
    assert.deepEqual(await chosen.locator("span").allTextContents(), ["Sum 19.3", "Average 4.825", "Min 0.1", "Max 10", "4 values"]);
    await cell(page, "Ann").click();
    await cell(page, "100").click({ modifiers: ["Shift"] });
    await cell(page, "Bob").click({ button: "right" });
    await page.getByRole("menuitem", { name: "Copy as Markdown" }).click();
    await choose(page, "Edit", "Paste from History…");
    await page.getByRole("dialog", { name: "Copied lately" }).locator("pre").getByText("| Cem\\|x | 100 |").waitFor();
  } finally {
    await app.close();
  }
});
