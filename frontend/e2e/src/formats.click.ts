// How a file is stored: its encoding and line separators in the status bar, and changing them.
import assert from "node:assert/strict";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

import { open, openFile } from "./app.ts";

const patient = { timeout: 60_000 };

test("a file is read as another encoding and converted from the status bar", async () => {
  const app = await open({ "names.txt": "placeholder\n", "plain.txt": "a\nb\n" }, { settings: { "editor.autoSave": "off" } });
  const { page } = app;
  const path = join(app.project, "names.txt");
  // "中文" in GBK.
  writeFileSync(path, Buffer.from([0xd6, 0xd0, 0xce, 0xc4, 0x0a]));
  try {
    const bar = page.getByRole("contentinfo", { name: "Status bar" });
    const line = page.locator(".cm-content").first().locator(".cm-line").first();
    await openFile(page, "names.txt", 1);
    await line.filter({ hasText: "中文" }).waitFor(patient);

    await bar.getByRole("button", { name: "Encoding: GBK" }).click(patient);
    const encodings = page.getByRole("dialog", { name: "File encoding" });
    await encodings.getByLabel("Find an encoding").fill("big");
    await encodings.getByRole("button", { name: /Big5/ }).click();
    await bar.getByRole("button", { name: "Encoding: Big5" }).waitFor(patient);
    await line.filter({ hasNotText: "中文" }).waitFor(patient);

    await bar.getByRole("button", { name: "Encoding: Big5" }).click();
    await encodings.getByRole("button", { name: /GBK/ }).click();
    await line.filter({ hasText: "中文" }).waitFor(patient);

    await bar.getByRole("button", { name: "Encoding: GBK" }).click();
    await encodings.getByRole("tab", { name: "Convert to" }).click();
    if (process.env.SHOTS) await page.screenshot({ path: join(process.env.SHOTS, "formats.png") });
    await encodings.getByRole("button", { name: /UTF-8/ }).click();
    await bar.getByRole("button", { name: "Encoding: UTF-8" }).waitFor(patient);
    assert.equal(readFileSync(path, "utf8"), "中文\n");

    await bar.getByRole("button", { name: "Line separator: LF" }).click();
    await page.getByRole("dialog", { name: "Line separators" }).getByRole("button", { name: /CRLF/ }).click();
    await bar.getByRole("button", { name: "Line separator: CRLF" }).waitFor(patient);
    assert.equal(readFileSync(path, "utf8"), "中文\r\n");

    // An encoding that cannot hold the text changes nothing and says why.
    await bar.getByRole("button", { name: "Encoding: UTF-8" }).click();
    await encodings.getByRole("tab", { name: "Convert to" }).click();
    await encodings.getByRole("button", { name: /windows-1252/ }).click();
    await page.getByText("The text has characters that windows-1252 cannot hold").waitFor(patient);
    assert.equal(readFileSync(path, "utf8"), "中文\r\n");

    // Unsaved changes are not thrown away by reading the file again.
    await line.click();
    await page.keyboard.type("x");
    await bar.getByRole("button", { name: "Encoding: UTF-8" }).click();
    await encodings.getByText("Save or undo the changes first").waitFor(patient);
    assert.equal(await encodings.getByRole("button", { name: /GBK/ }).isDisabled(), true);
  } finally {
    await app.close();
  }
});
