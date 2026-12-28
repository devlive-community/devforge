// Blocks of code a plugin draws, with the Mermaid plugin: in a Markdown preview and as a file.
import assert from "node:assert/strict";
import { test } from "node:test";

import type { Page } from "playwright-core";

import { open, openFile } from "./app.ts";
import { model, settings } from "./model.ts";

const FLOW = "```mermaid\nflowchart LR\n  A[Order] --> B{Stock?}\n  B -->|yes| C[Ship]\n```\n";

/** What the pictures shown say. */
const drawn = (page: Page) =>
  page.locator(".df-drawing img").evaluateAll((images) =>
    images.map((image) => decodeURIComponent((image as HTMLImageElement).src).replace(/<style[\s\S]*?<\/style>/g, "").replace(/<[^>]*>/g, " ")),
  );

test("diagrams of a document are drawn as they are typed", async () => {
  const app = await open({ "guide.md": `# Guide\n\n${FLOW}\n\`\`\`js\nlet a;\n\`\`\`\n` });
  const { page } = app;
  try {
    await openFile(page, "guide.md");
    await page.getByRole("button", { name: "Show preview" }).click();
    const preview = page.getByRole("document", { name: "Preview" });
    const picture = preview.getByRole("img", { name: "Diagram" });
    await picture.waitFor();
    assert.ok(await picture.evaluate((image) => (image as HTMLImageElement).complete && (image as HTMLImageElement).naturalWidth > 100));
    assert.match((await drawn(page))[0] ?? "", /Order/);
    assert.equal(await preview.locator("pre:visible").count(), 1, "other code stays as it is");
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: `${process.env.CLICK_SHOTS}/diagram.png` });

    // While it is wrong the last picture stays, with the reason below it.
    await page.locator(".cm-line", { hasText: "C[Ship]" }).click();
    await page.keyboard.press("End");
    await page.keyboard.type("\nC --");
    await preview.getByText(/The diagram cannot be drawn, line 4/).waitFor();
    await picture.waitFor();
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: `${process.env.CLICK_SHOTS}/diagram-wrong.png` });
    await page.keyboard.type("> D[Deliver]");
    await page.waitForFunction(() => decodeURIComponent(document.querySelector<HTMLImageElement>(".df-drawing img")?.src ?? "").includes("Deliver"));
    assert.equal(await preview.getByText(/cannot be drawn/).count(), 0);

    // Another theme, another picture.
    const before = await picture.getAttribute("src");
    await page.evaluate(() => document.documentElement.classList.toggle("dark"));
    await page.waitForFunction((src) => document.querySelector<HTMLImageElement>(".df-drawing img")?.getAttribute("src") !== src, before);
  } finally {
    await app.close();
  }
});

test("a file that is a diagram is drawn beside its text", async () => {
  const app = await open({ "flow.mmd": "sequenceDiagram\n  Alice->>Bob: Hello\n" });
  const { page } = app;
  try {
    await openFile(page, "flow.mmd");
    await page.getByRole("button", { name: "Show preview" }).click();
    const picture = page.getByRole("img", { name: "flow.mmd" });
    await picture.waitFor();
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: `${process.env.CLICK_SHOTS}/diagram-file.png` });
    await page.locator(".cm-content:visible").click();
    await page.keyboard.press("ControlOrMeta+A");
    await page.keyboard.type("nonsense");
    await page.getByRole("status").filter({ hasText: "This kind of diagram is not known" }).waitFor();
  } finally {
    await app.close();
  }
});

test("a diagram in an AI answer is drawn, one that is wrong stays text", async () => {
  const { server, url } = await model(() => ({
    delta: { role: "assistant", content: `Orders:\n\n${FLOW}\nand\n\n\`\`\`mermaid\nflowchart LR\n A--\n\`\`\`\n` },
    finish: "stop",
  }));
  const app = await open({ "a.txt": "" }, { settings: settings(url) });
  const { page } = app;
  try {
    await page.getByRole("button", { name: "AI Chat", exact: true }).click();
    const window = page.getByRole("region", { name: "AI Chat", exact: true });
    await window.getByRole("textbox", { name: "Question" }).fill("Draw it");
    await page.keyboard.press("Enter");
    await window.getByRole("img", { name: "Diagram" }).waitFor({ timeout: 30_000 });
    assert.match((await drawn(page))[0] ?? "", /Order/);
    await window.locator("pre:visible", { hasText: "A--" }).waitFor();
    assert.equal(await window.getByText(/cannot be drawn/).count(), 0);
  } finally {
    await app.close();
    server.close();
  }
});
