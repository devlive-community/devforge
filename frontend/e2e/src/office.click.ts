// Word, Excel and PowerPoint documents: shown, searched, and read by the Agent.
import assert from "node:assert/strict";
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

import { open } from "./app.ts";
import { type Asked, model, settings } from "./model.ts";
import { rels, zip } from "./zip.ts";

const START = (main: string) => ({ "_rels/.rels": rels({ r1: ["officeDocument", main] }) });

const word = (limit: string) => zip({
  ...START("word/document.xml"),
  "word/document.xml": `<w:document><w:body><w:p><w:pPr><w:outlineLvl w:val="0"/></w:pPr><w:r><w:t>订单服务设计</w:t></w:r></w:p>
    <w:p><w:r><w:t>The retry </w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>limit is ${limit}</w:t></w:r></w:p>
    ${"<w:p><w:r><w:t>More words.</w:t></w:r></w:p>".repeat(80)}
    <w:tbl><w:tr><w:tc><w:p><w:r><w:t>每秒</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>1200</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:body></w:document>`,
});

const book = () => zip({
  ...START("xl/workbook.xml"),
  "xl/_rels/workbook.xml.rels": rels({ r1: ["worksheet", "worksheets/one.xml"], r2: ["worksheet", "worksheets/two.xml"] }),
  "xl/workbook.xml": `<workbook><sheets><sheet name="Sales" r:id="r1"/><sheet name="Far" r:id="r2"/></sheets></workbook>`,
  "xl/worksheets/one.xml": `<worksheet><sheetData><row r="1"><c r="A1"><v>2</v></c><c r="B1"><f>A1*21</f><v>42</v></c></row></sheetData></worksheet>`,
  "xl/worksheets/two.xml": `<worksheet><sheetData><row r="5000"><c r="AZ5000" t="str"><v>needle</v></c></row></sheetData></worksheet>`,
});

const slides = () => zip({
  ...START("ppt/presentation.xml"),
  "ppt/_rels/presentation.xml.rels": rels({ a: ["slide", "slides/slide1.xml"] }),
  "ppt/presentation.xml": `<p:presentation><p:sldIdLst><p:sldId id="1" r:id="a"/></p:sldIdLst></p:presentation>`,
  "ppt/slides/slide1.xml": `<p:sld><p:cSld><p:spTree><p:sp><p:nvSpPr><p:nvPr><p:ph type="title"/></p:nvPr></p:nvSpPr><p:txBody><a:p><a:r><a:t>Plans</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:sld>`,
});

test("Office documents are shown, searched and read anew", async () => {
  const app = await open({ "a.txt": "one\n" });
  const { page, project } = app;
  const show = async (name: string, bytes: Buffer) => {
    writeFileSync(join(project, name), bytes);
    await page.getByRole("treeitem", { name }).dblclick();
  };
  try {
    await show("spec.docx", word("seven"));
    const doc = page.getByRole("document", { name: "spec.docx" });
    await doc.getByRole("heading", { name: "订单服务设计" }).waitFor();
    const find = page.getByRole("textbox", { name: "Find" }).locator("visible=true");
    await find.fill("RETRY limit");
    await page.keyboard.press("Enter");
    await page.getByText("1 of 1", { exact: true }).waitFor();
    await find.fill("1200");
    await page.keyboard.press("Enter");
    const cell = doc.getByRole("cell", { name: "1200" });
    await cell.waitFor();
    const where = await doc.evaluate((box) => box.scrollTop);
    assert.ok(where > 200, "the place found is in view");
    writeFileSync(join(project, "spec.docx"), word("eleven"));
    await doc.getByText("limit is eleven").waitFor({ state: "attached", timeout: 10_000 });
    assert.equal(await doc.evaluate((box) => box.scrollTop), where);

    await show("sales.xlsx", book());
    const grid = page.getByRole("grid", { name: "sales.xlsx Sales" });
    await grid.getByRole("gridcell", { name: "42" }).click();
    const content = page.getByRole("status", { name: "Content of the cell" });
    await content.getByText("=A1*21").waitFor();
    await find.fill("needle");
    await page.keyboard.press("Enter");
    await page.getByRole("grid", { name: "sales.xlsx Far" }).getByRole("gridcell", { name: "needle", selected: true }).waitFor();
    await page.getByText("AZ5000", { exact: true }).waitFor();

    await show("plans.pptx", slides());
    await page.getByRole("region", { name: "Slide 1" }).getByRole("heading", { name: "Plans" }).waitFor();

    await show("no.docx", Buffer.from("looks like text\n"));
    await page.getByText("This file is not an Office document, or it is damaged").waitFor();
  } finally {
    await app.close();
  }
});

test("the agent reads Office documents, and is asked about cells", async () => {
  const seen: Asked[] = [];
  const { server, url } = await model((asked) => {
    seen.push(asked);
    return seen.length === 1
      ? { delta: { role: "assistant", tool_calls: [{ index: 0, id: "c1", type: "function", function: { name: "read_file", arguments: JSON.stringify({ path: "spec.docx" }) } }] }, finish: "tool_calls" }
      : { delta: { role: "assistant", content: "Read." }, finish: "stop" };
  });
  const app = await open({ "a.txt": "one\n" }, { settings: settings(url) });
  const { page, project } = app;
  try {
    writeFileSync(join(project, "spec.docx"), word("seven"));
    writeFileSync(join(project, "sales.xlsx"), book());
    await page.getByRole("treeitem", { name: "sales.xlsx" }).dblclick();
    const grid = page.getByRole("grid", { name: "sales.xlsx Sales" });
    await grid.getByRole("gridcell", { name: "2", exact: true }).click();
    await grid.getByRole("gridcell", { name: "42" }).click({ modifiers: ["Shift"] });
    await page.getByRole("button", { name: "Ask the Agent" }).click();
    await page.getByRole("button", { name: "Ask about the selected cells" }).click();
    const window = page.getByRole("region", { name: "AI Agent", exact: true });
    await window.getByText("sales.xlsx (Sales A1-B1).txt").waitFor();
    await window.getByRole("textbox", { name: "Task" }).fill("Compare");
    await window.getByRole("button", { name: "Start", exact: true }).click();
    await window.getByText("Read.", { exact: true }).waitFor({ timeout: 30_000 });
    assert.match(JSON.stringify(seen[0]?.messages), /2\\{1,3}t42/);
    const told = seen[1]?.messages.find((message) => message.role === "tool");
    assert.match(JSON.stringify(told?.content), /# 订单服务设计.*limit is seven/);
  } finally {
    await app.close();
    server.close();
  }
});
