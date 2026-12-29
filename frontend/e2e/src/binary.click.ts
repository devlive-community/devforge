import assert from "node:assert/strict";
import { truncateSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

import { choose, open } from "./app.ts";

/** 100 000 bytes: a mark at the start, a word far behind, zeros between. */
function data(): Buffer {
  const bytes = Buffer.alloc(100_000);
  bytes.set([0xca, 0xfe, 0xba, 0xbe, 0xff, 0xff]);
  bytes.write("needle", 70_000, "utf8");
  return bytes;
}

test("a file that is not text shows its bytes, and is searched", async () => {
  const app = await open({ "a.txt": "one\n" }, { settings: { "editor.fileTypes": { ".bin": "bytes" } } });
  const { page, project } = app;
  try {
    writeFileSync(join(project, "data.bin"), data());
    await page.getByRole("treeitem", { name: "data.bin" }).dblclick();
    const grid = page.getByRole("grid", { name: "data.bin" });
    await grid.getByText("CA", { exact: true }).waitFor({ timeout: 15_000 });
    await page.getByText("100,000 bytes").waitFor();
    // What the first two bytes say, in one order and in the other.
    await grid.getByText("CA", { exact: true }).click();
    const values = page.getByRole("complementary", { name: "Values at the cursor" });
    await values.getByText("65226", { exact: true }).waitFor();
    await page.getByRole("combobox", { name: "Byte order" }).click();
    await page.getByRole("option", { name: "Big-endian" }).click();
    await values.getByText("51966", { exact: true }).waitFor();
    // A word far away, then bytes back at the start.
    await page.getByRole("textbox", { name: "Find" }).fill("needle");
    await page.keyboard.press("Enter");
    await page.getByText("Offset 0x11170 (70,000)").waitFor();
    await page.getByText("6 bytes selected").waitFor();
    await grid.getByRole("rowheader", { name: "00011170" }).waitFor();
    await page.getByRole("combobox", { name: "What to look for" }).click();
    await page.getByRole("option", { name: "Bytes" }).click();
    await page.getByRole("textbox", { name: "Find" }).fill("ff f");
    await page.keyboard.press("Enter");
    await page.getByText("Type pairs of hexadecimal digits").waitFor();
    await page.getByRole("textbox", { name: "Find" }).fill("ff ff");
    await page.getByRole("button", { name: "Next" }).click();
    await page.getByText("Offset 0x4 (4)").waitFor();
    await page.getByRole("textbox", { name: "Go to offset" }).fill("0x1869F");
    await page.keyboard.press("Enter");
    await page.getByText("Offset 0x1869F (99,999)").waitFor();
    await grid.getByRole("rowheader", { name: "00018690" }).waitFor();
    // Text files are opened as before.
    await page.getByRole("treeitem", { name: "a.txt" }).dblclick();
    await page.locator(".cm-content").getByText("one").waitFor();
  } finally {
    await app.close();
  }
});

test("a file of several gigabytes opens at once, up to its last byte", async () => {
  const app = await open({ "a.txt": "one\n" }, { settings: { "editor.fileTypes": { ".bin": "bytes" } } });
  const { page, project } = app;
  try {
    const size = 3 * 1024 ** 3;
    writeFileSync(join(project, "huge.bin"), data());
    // Without taking the room on the disk.
    truncateSync(join(project, "huge.bin"), size);
    const before = Date.now();
    await page.getByRole("treeitem", { name: "huge.bin" }).dblclick();
    const grid = page.getByRole("grid", { name: "huge.bin" });
    await grid.getByText("CA", { exact: true }).waitFor({ timeout: 15_000 });
    assert.ok(Date.now() - before < 5000, `${Date.now() - before} ms`);
    await grid.evaluate((box) => box.scrollTo(0, box.scrollHeight));
    await grid.getByRole("rowheader", { name: "BFFFFFF0" }).waitFor();
    await grid.evaluate((box) => box.scrollTo(0, 0));
    await grid.getByRole("rowheader", { name: "00000000" }).waitFor();
    await choose(page, "File", "Save All");
  } finally {
    await app.close();
  }
});

test("without a viewer it says so, and shows the text when asked", async () => {
  const app = await open({ "data": "one\0two\n" }, { without: ["hex"] });
  const { page } = app;
  try {
    await page.getByRole("treeitem", { name: "data" }).dblclick();
    await page.getByText("This is not a text file").waitFor();
    await page.getByText("It has 8 bytes.").waitFor();
    await page.getByRole("button", { name: "Open as text" }).click();
    await page.locator(".cm-content").getByText("two").waitFor();
    assert.equal(await page.getByRole("tab", { name: "data" }).count(), 1);
  } finally {
    await app.close();
  }
});
