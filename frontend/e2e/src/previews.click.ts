// Pictures in tabs of their own, and tables and drawings beside their text.
import assert from "node:assert/strict";
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

import { open, openFile } from "./app.ts";

/** A red picture of 2 by 1. */
const PNG = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAIAAAB7QOjdAAAAD0lEQVR4nGP4z8DwHwwBAA/+Av6nqyLoAAAAAElFTkSuQmCC";

test("a picture is shown, made larger, and there after opening the project again", async () => {
  const app = await open({ "red.png": "", "broken.png": "" });
  const { page } = app;
  try {
    writeFileSync(join(app.project, "red.png"), Buffer.from(PNG, "base64"));
    const item = page.getByRole("treeitem", { name: "red.png" });
    await item.dblclick();
    const picture = page.getByRole("img", { name: "red.png" });
    await page.getByText("2 × 1").waitFor();
    const width = () => picture.evaluate((image) => image.getBoundingClientRect().width);
    assert.equal(await width(), 2);
    await page.getByRole("button", { name: "Zoom In" }).click({ clickCount: 4 });
    assert.ok((await width()) > 4);
    await page.getByRole("button", { name: "Fit to window" }).click();
    assert.equal(await width(), 2);
    // Opened again it is the same tab.
    await item.dblclick();
    assert.equal(await page.getByRole("tab", { name: "red.png" }).count(), 1);

    await page.waitForTimeout(1500);
    await app.reload();
    await page.getByText("2 × 1").waitFor();
    await page.getByRole("button", { name: "Close red.png" }).click();
    await picture.waitFor({ state: "detached" });
  } finally {
    await app.close();
  }
});

test("a CSV file is shown as a table that is ordered and filtered", async () => {
  const many = Array.from({ length: 3000 }, (_, i) => `person ${i},${3000 - i}`).join("\n");
  const app = await open({ "people.csv": `name,age\n"Lee, Ann",41\nBo,7\n${many}\n` }, { without: ["tables"] });
  const { page } = app;
  try {
    await openFile(page, "people.csv");
    await page.getByRole("button", { name: "Show preview" }).click();
    const table = page.getByRole("table", { name: "Preview" });
    await table.getByRole("cell", { name: "Lee, Ann" }).waitFor();
    await page.getByText("3,002 rows").waitFor();
    assert.ok((await table.getByRole("row").count()) < 200, "only the rows in sight are drawn");
    await table.getByRole("button", { name: "age" }).click();
    assert.equal(await table.getByRole("row").nth(1).innerText().then((s) => s.replace(/\s+/g, " ")), "person 2999 1");
    await page.getByRole("searchbox", { name: "Filter rows" }).fill("bo");
    await page.getByText("1 row", { exact: true }).waitFor();
    await table.getByRole("cell", { name: "Bo" }).click();
    await page.locator(".cm-activeLine", { hasText: "Bo,7" }).waitFor();
  } finally {
    await app.close();
  }
});

test("a drawing follows its text", async () => {
  const app = await open({ "logo.svg": '<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><rect width="40" height="20"/></svg>\n' });
  const { page } = app;
  try {
    await openFile(page, "logo.svg");
    await page.getByRole("button", { name: "Show preview" }).click();
    await page.getByText("40 × 20").waitFor();
    await page.locator(".cm-content:visible").click();
    await page.keyboard.press("ControlOrMeta+a");
    await page.keyboard.type('<svg xmlns="http://www.w3.org/2000/svg" width="60" height="30"></svg>');
    await page.getByText("60 × 30").waitFor();
  } finally {
    await app.close();
  }
});
