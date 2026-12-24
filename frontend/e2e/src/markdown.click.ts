// The preview of a Markdown document beside its editor.
import assert from "node:assert/strict";
import { test } from "node:test";

import { open, openFile } from "./app.ts";

const PICTURE = '<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><rect width="40" height="20"/></svg>';

test("a document is previewed as it is typed, with its pictures and links", async () => {
  const lines = Array.from({ length: 80 }, (_, i) => `Paragraph ${i}\n`).join("\n");
  const app = await open({
    "guide.md": `# Guide\n\n![Logo](docs/logo.svg) ![Far](https://example.com/far.png)\n\n[Notes](docs/notes.md) and [the end](#the-end)\n\n<img src=x onerror="window.hacked=1"><b class="fixed">raw</b>\n\n${lines}\n## The End\n`,
    "docs/notes.md": "# Notes\n",
    "docs/logo.svg": PICTURE,
  });
  const { page } = app;
  try {
    await openFile(page, "guide.md");
    await page.getByRole("button", { name: "Show preview" }).click();
    const preview = page.getByRole("document", { name: "Preview" });
    await preview.getByRole("heading", { name: "Guide" }).waitFor();
    await page.waitForFunction(() => {
      const image = document.querySelector<HTMLImageElement>('.df-markdown img[alt="Logo"]');
      return image?.src.startsWith("data:image/svg+xml") && image.naturalWidth === 40;
    });
    assert.equal(await preview.locator('img[alt="Far"]').getAttribute("src"), null, "nothing is loaded from the web");
    assert.equal(await page.evaluate(() => "hacked" in window), false);
    assert.equal(await preview.locator("b").getAttribute("class"), null);

    const editor = page.locator(".cm-content:visible");
    await editor.locator(".cm-line").first().click();
    await page.keyboard.press("End");
    await page.keyboard.type(" to counting");
    await preview.getByRole("heading", { name: "Guide to counting" }).waitFor();

    // The preview goes where the editor goes.
    await page.locator(".cm-scroller:visible").evaluate((scroller) => (scroller.scrollTop = scroller.scrollHeight));
    await page.waitForFunction(() => (document.querySelector(".df-markdown")?.scrollTop ?? 0) > 200);
    await page.locator(".cm-scroller:visible").evaluate((scroller) => (scroller.scrollTop = 0));
    await page.waitForFunction(() => document.querySelector(".df-markdown")?.scrollTop === 0);
    await preview.getByRole("link", { name: "the end" }).click();
    await page.waitForFunction(() => (document.querySelector(".df-markdown")?.scrollTop ?? 0) > 200);

    await preview.getByRole("link", { name: "Notes" }).click();
    await page.getByRole("tab", { name: /notes\.md/ }).waitFor();
  } finally {
    await app.close();
  }
});
