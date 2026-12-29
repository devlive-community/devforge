// PDF documents: shown, searched, and read by the Agent.
import assert from "node:assert/strict";
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

import type { Page } from "playwright-core";

import { open, openFile } from "./app.ts";
import { type Asked, model, settings } from "./model.ts";

const SPEC = `<style>section { break-after: page } p { width: 340px }</style>
<section><h1>订单服务设计</h1><p>The retry limit is seven and every request is written down before it is sent to the other office.</p><a href="#limits">Limits</a></section>
<section><h2>Architecture</h2><p>Nothing here.</p></section>
<section><h2 id="limits">Limits</h2><p>每秒处理 1200 个请求。</p></section>`;

/** Prints `html` as a PDF document. */
async function printed(page: Page, html: string): Promise<Buffer> {
  const other = await (page.context().browser() ?? assert.fail()).newPage();
  await other.setContent(html);
  const pdf = await other.pdf({ outline: true, tagged: true });
  await other.close();
  return pdf;
}

/** Opens the document `name` made of `html`. */
async function shown(page: Page, project: string, name: string, html: string) {
  writeFileSync(join(project, name), await printed(page, html));
  await page.getByRole("treeitem", { name }).dblclick();
  return page.getByRole("document", { name });
}

test("a PDF document is shown, searched and followed by its contents", async () => {
  const app = await open({ "a.txt": "one\n" });
  const { page, project } = app;
  try {
    const doc = await shown(page, project, "spec.pdf", SPEC);
    await doc.locator(".df-pdf-text").getByText("订单服务设计").waitFor({ timeout: 20_000 });
    await page.getByText("of 3", { exact: true }).waitFor();
    // Over the end of a line, whatever the case.
    const find = page.getByRole("textbox", { name: "Find" });
    await find.fill("REQUEST IS written down");
    await page.keyboard.press("Enter");
    await page.getByText("1 of 1", { exact: true }).waitFor();
    await doc.locator("[data-hit=current]").first().waitFor();
    await find.fill("1200 个请求");
    await page.keyboard.press("Enter");
    await doc.locator("[data-page='3'] [data-hit=current]").first().waitFor();
    const number = page.getByRole("textbox", { name: "Page" });
    assert.equal(await number.inputValue(), "3");
    await find.fill("absent");
    await page.keyboard.press("Enter");
    await page.getByText("Nothing found").waitFor();
    await number.fill("1");
    await page.keyboard.press("Enter");
    // A larger page keeps the place, and has its text where its picture has it.
    await page.getByRole("button", { name: "Zoom in" }).click();
    await page.getByRole("button", { name: "Contents", exact: true }).click();
    await page.getByRole("navigation", { name: "Contents" }).getByRole("button", { name: "Architecture" }).click();
    await doc.locator("[data-page='2'] .df-pdf-text").getByText("Architecture").waitFor();
    await page.waitForFunction(() => document.querySelector<HTMLInputElement>("input[aria-label=Page]")?.value === "2");
    // What is no document says so.
    writeFileSync(join(project, "no.pdf"), "looks like text\n");
    await page.getByRole("treeitem", { name: "no.pdf" }).dblclick();
    await page.getByText("This file is not a PDF document, or it is damaged").waitFor();
  } finally {
    await app.close();
  }
});

test("the agent reads a PDF document, and is asked from its viewer", async () => {
  const seen: Asked[] = [];
  const calls = ["spec.pdf", "scan.pdf"];
  const { server, url } = await model((asked) => {
    seen.push(asked);
    const path = calls.shift();
    return path
      ? { delta: { role: "assistant", tool_calls: [{ index: 0, id: `call_${path}`, type: "function", function: { name: "read_file", arguments: JSON.stringify({ path }) } }] }, finish: "tool_calls" }
      : { delta: { role: "assistant", content: `Answer ${seen.length}.` }, finish: "stop" };
  });
  const app = await open({ "a.txt": "one\n" }, { settings: settings(url) });
  const { page, project } = app;
  try {
    writeFileSync(join(project, "scan.pdf"), await printed(page, "<div style='width:200px;height:200px;background:#888'></div>"));
    const doc = await shown(page, project, "spec.pdf", SPEC);
    const line = doc.locator(".df-pdf-text").getByText("订单服务设计");
    await line.waitFor({ timeout: 20_000 });
    const ask = async (what: string) => {
      await page.getByRole("button", { name: "Ask the Agent" }).click();
      await page.getByRole("button", { name: what }).click();
    };
    // The whole document is mentioned, and read as text both then and by the tool.
    await ask("Ask about the whole document");
    const window = page.getByRole("region", { name: "AI Agent", exact: true });
    const box = window.getByRole("textbox", { name: "Task" });
    await page.waitForFunction(() => document.querySelector<HTMLTextAreaElement>("textarea[aria-label=Task]")?.value === "@file:spec.pdf ");
    await box.pressSequentially("What is the limit?");
    await window.getByRole("button", { name: "Start", exact: true }).click();
    await window.getByText("Answer 3.").waitFor({ timeout: 40_000 });
    assert.match(JSON.stringify(seen[0]?.messages), /=== Page 3 of 3 ===.{0,40}Limits.{0,10}每秒处理 1200 个请求/);
    const told = seen[2]?.messages.filter((message) => message.role === "tool").map((message) => JSON.stringify(message.content)) ?? [];
    assert.match(told[0] ?? "", /=== Page 1 of 3 ===.*订单服务设计.*retry limit is seven/);
    assert.match(told[1] ?? "", /file-text\.failed.*its pages are pictures/);
    // The selected text and the page itself go along with the next message.
    await line.click({ clickCount: 3 });
    await ask("Ask about the selected text");
    await window.getByText("spec.pdf (1).txt").waitFor();
    await ask("Ask about this page as a picture");
    await window.getByRole("list", { name: "Pictures" }).getByRole("img").waitFor();
    await box.fill("And this?");
    await window.getByRole("button", { name: "Start", exact: true }).click();
    await window.getByText("Answer 4.").waitFor({ timeout: 30_000 });
    const last = JSON.stringify(seen[3]?.messages.at(-1));
    assert.match(last, /订单服务设计/);
    assert.match(last, /data:image\/png;base64/);
  } finally {
    await app.close();
    server.close();
  }
});

test("a PDF document changed on disk is read anew in its place", async () => {
  const app = await open({ "a.txt": "one\n" });
  const { page, project } = app;
  try {
    const doc = await shown(page, project, "spec.pdf", SPEC);
    await doc.locator(".df-pdf-text").getByText("订单服务设计").waitFor({ timeout: 20_000 });
    await page.getByRole("button", { name: "Zoom in" }).click();
    const number = page.getByRole("textbox", { name: "Page" });
    await number.fill("3");
    await page.keyboard.press("Enter");
    await doc.locator("[data-page='3'] .df-pdf-text").getByText("1200").waitFor();
    const where = await doc.evaluate((box) => box.scrollTop);
    writeFileSync(join(project, "spec.pdf"), await printed(page, SPEC.replace("1200", "4500").concat("<section><p>More</p></section>")));
    await doc.locator("[data-page='3'] .df-pdf-text").getByText("4500").waitFor({ timeout: 10_000 });
    await page.getByText("of 4", { exact: true }).waitFor();
    assert.ok(Math.abs((await doc.evaluate((box) => box.scrollTop)) - where) < 3);
    assert.equal(await page.getByRole("alert").count(), 0);
  } finally {
    await app.close();
  }
});

test("the text of a PDF document outside the project goes along to the Agent", async () => {
  const seen: Asked[] = [];
  const { server, url } = await model((asked) => {
    seen.push(asked);
    return { delta: { role: "assistant", content: "Read." }, finish: "stop" };
  });
  const app = await open({ "guide.md": "[Far](../far.pdf)\n" }, { settings: settings(url) });
  const { page, project } = app;
  try {
    writeFileSync(join(project, "../far.pdf"), await printed(page, SPEC));
    await openFile(page, "guide.md");
    await page.getByRole("button", { name: "Show preview" }).click();
    await page.getByRole("document", { name: "Preview" }).getByText("Far").click();
    const doc = page.getByRole("document", { name: "far.pdf" });
    await doc.locator(".df-pdf-text").getByText("订单服务设计").waitFor({ timeout: 20_000 });
    await page.getByRole("button", { name: "Ask the Agent" }).click();
    await page.getByRole("button", { name: "Ask about the whole document" }).click();
    const window = page.getByRole("region", { name: "AI Agent", exact: true });
    await window.getByText("far.pdf.txt").waitFor({ timeout: 15_000 });
    await window.getByRole("textbox", { name: "Task" }).fill("What is the limit?");
    await window.getByRole("button", { name: "Start", exact: true }).click();
    await window.getByText("Read.", { exact: true }).waitFor({ timeout: 30_000 });
    assert.match(JSON.stringify(seen[0]?.messages), /=== Page 3 of 3 ===.{0,40}Limits.{0,10}每秒处理 1200 个请求/);
  } finally {
    await app.close();
    server.close();
  }
});
