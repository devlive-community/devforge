// The preview of a Markdown document beside its editor.
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

import { choose, open, openFile } from "./app.ts";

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
    await page.getByRole("button", { name: "Side by side" }).click();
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
    // And the editor where the preview goes.
    await page.locator(".cm-line:visible", { hasText: "## The End" }).waitFor();
    await page.waitForTimeout(300);
    await preview.getByText("Paragraph 40", { exact: true }).evaluate((line) => line.scrollIntoView({ block: "start" }));
    await page.locator(".cm-line:visible", { hasText: /^Paragraph 41$/ }).waitFor();
    const top = await page.evaluate(() => {
      const at = document.querySelector(".cm-scroller")!.getBoundingClientRect().top;
      return [...document.querySelectorAll(".cm-line")].find((line) => line.textContent && line.getBoundingClientRect().bottom > at + 30)?.textContent;
    });
    assert.match(top ?? "", /^Paragraph (39|40|41|42)$/);

    await preview.getByRole("link", { name: "Notes" }).click();
    await page.getByRole("tab", { name: /notes\.md/ }).waitFor();
  } finally {
    await app.close();
  }
});

test("tables, contents, links and pictures are helped with", async () => {
  const app = await open({
    "guide.md": "# Guide\n\n[Notes](docs/gone.md)\n\n## One\n\n|a|b|\n|-|-|\n|long|1|\n\n## Two\n\n",
    "docs/notes.md": "# Notes\n",
  });
  const { page, project } = app;
  try {
    await openFile(page, "guide.md");
    const lines = () => page.locator(".cm-content:visible .cm-line").allTextContents();
    const line = (text: string) => page.locator(".cm-content:visible .cm-line").filter({ hasText: text }).first();
    await page.locator(".cm-lintRange-warning:visible").filter({ hasText: "docs/gone.md" }).first().waitFor();

    await line("# Guide").click();
    await choose(page, "Edit", "Show Quick Fixes…");
    await page.getByText("Insert table of contents").click();
    await line("- [Two](#two)").waitFor();

    await choose(page, "Edit", "Reformat Code");
    await line("| long | 1   |").waitFor();
    assert.ok((await lines()).includes("| a    | b   |"));

    // A link being written is offered the files.
    await page.locator(".cm-content:visible .cm-line").last().click();
    await page.keyboard.type("[more](docs/");
    await page.locator(".cm-tooltip-autocomplete").getByText("notes.md").click();
    await line("[more](docs/notes.md)").waitFor();

    await page.keyboard.press("End");
    await page.keyboard.press("Enter");
    await page.evaluate(() => {
      const bytes = Uint8Array.from(atob("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg=="), (c) => c.charCodeAt(0));
      const clipboardData = new DataTransfer();
      clipboardData.items.add(new File([bytes], "image.png", { type: "image/png" }));
      document.activeElement?.dispatchEvent(new ClipboardEvent("paste", { clipboardData, bubbles: true, cancelable: true }));
    });
    await line("![](images/guide.png)").waitFor();
    assert.ok(existsSync(join(project, "images/guide.png")));
    await page.keyboard.type("A dot");
    await line("![A dot](images/guide.png)").waitFor();
  } finally {
    await app.close();
  }
});
