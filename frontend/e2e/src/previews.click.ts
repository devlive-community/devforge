// Pictures in tabs of their own, and tables and drawings beside their text.
import assert from "node:assert/strict";
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

import { choose, open, openFile } from "./app.ts";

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
    await page.getByRole("button", { name: "Side by side" }).click();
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
    await page.getByRole("button", { name: "Side by side" }).click();
    await page.getByText("40 × 20").waitFor();
    await page.locator(".cm-content:visible").click();
    await page.keyboard.press("ControlOrMeta+a");
    await page.keyboard.type('<svg xmlns="http://www.w3.org/2000/svg" width="60" height="30"></svg>');
    await page.getByText("60 × 30").waitFor();
  } finally {
    await app.close();
  }
});

test("where a preview is shown is chosen, remembered for the file and set for its kind", async () => {
  const text = `# Guide\n\n${Array.from({ length: 90 }, (_, i) => `Paragraph ${i}\n`).join("\n")}\nneedle here\n`;
  const app = await open({ "a.md": text, "b.md": "# Other\n", "c.txt": "plain\n" });
  const { page } = app;
  const layout = (name: string) => page.getByRole("group", { name: "Preview layout" }).getByRole("button", { name, exact: true });
  const chosen = (name: string) => page.locator(`[aria-label="Preview layout"] [aria-label="${name}"][aria-pressed="true"]`).waitFor();
  const preview = page.getByRole("document", { name: "Preview" }).filter({ visible: true });
  const editor = page.locator(".cm-content:visible");
  const box = async (shown: typeof preview) => (await shown.boundingBox())!;
  try {
    await openFile(page, "a.md");
    await chosen("Editor only");
    assert.equal(await preview.count(), 0);
    await layout("Editor above preview").click();
    await preview.getByRole("heading", { name: "Guide" }).waitFor();
    assert.ok((await box(preview)).y > (await box(page.locator(".cm-scroller:visible"))).y + 100);
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: `${process.env.CLICK_SHOTS}/preview-below.png` });
    // The edge is moved with the keys, and stays there.
    const edge = page.getByRole("separator", { name: "Resize preview" });
    await edge.press("ArrowUp");
    await edge.press("ArrowUp");
    assert.equal(await edge.getAttribute("aria-valuenow"), "40");

    // For all files of the kind, but not for one that was given another.
    await choose(page, "Window", "Preview > Use This Layout for Files of This Type");
    await page.getByText(".md files now open as “Editor above preview”").waitFor();
    await openFile(page, "b.md");
    await chosen("Editor above preview");
    await layout("Preview only").click();
    await editor.waitFor({ state: "detached" }).catch(() => undefined);
    assert.equal(await editor.count(), 0);
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: `${process.env.CLICK_SHOTS}/preview-only.png` });
    await openFile(page, "c.txt");
    assert.equal(await page.getByRole("group", { name: "Preview layout" }).count(), 0);

    await page.waitForTimeout(1500);
    await app.reload();
    await page.getByRole("tab", { name: "b.md" }).click();
    await chosen("Preview only");
    await preview.getByRole("heading", { name: "Other" }).waitFor();
    await page.getByRole("tab", { name: "a.md" }).click();
    await chosen("Editor above preview");
    assert.equal(await edge.filter({ visible: true }).getAttribute("aria-valuenow"), "40");

    // Asked for a place in the text, a preview alone makes room for it, until it is chosen again.
    await layout("Preview only").click();
    await choose(page, "Edit", "Find…");
    await page.getByRole("textbox", { name: "Find" }).fill("needle");
    await chosen("Side by side");
    await page.keyboard.press("Enter");
    await page.locator(".cm-line:visible", { hasText: "needle here" }).waitFor();
    await layout("Preview only").click();
    await choose(page, "Window", "Preview > Show or Hide Preview");
    await chosen("Editor only");
    await choose(page, "Window", "Preview > Show or Hide Preview");
    await chosen("Preview only");
  } finally {
    await app.close();
  }
});
