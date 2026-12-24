// Misspelled words in comments: marked, corrected and kept.
import { test } from "node:test";

import { choose, open, openFile } from "./app.ts";

test("a misspelled word in a comment is corrected, another one kept", async () => {
  const app = await open({ "notes.md": "We recieve the parts.\n\nThen frobnicate them, `wrnog`.\n" });
  const { page } = app;
  try {
    await openFile(page, "notes.md");
    const marked = page.locator(".cm-lintRange-info:visible");
    await marked.filter({ hasText: /^recieve$/ }).waitFor();
    await marked.filter({ hasText: /^frobnicate$/ }).waitFor();

    await page.locator(".cm-line", { hasText: "recieve" }).getByText("recieve").click();
    await choose(page, "Edit", "Show Quick Fixes…");
    await page.getByText("Change to “receive”").click();
    await page.locator(".cm-line", { hasText: "We receive the parts." }).waitFor();
    await choose(page, "File", "Save All");

    await page.locator(".cm-line").getByText("frobnicate").click();
    await choose(page, "Edit", "Show Quick Fixes…");
    await page.getByText("Add “frobnicate” to the dictionary").click();
    await marked.first().waitFor({ state: "detached" });
  } finally {
    await app.close();
  }
});
