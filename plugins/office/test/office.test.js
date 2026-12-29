import assert from "node:assert/strict";
import { test } from "node:test";

import { boxOf, cellsText, columnAt, edges, findCells, nameOf } from "../ui/office/grid.js";
import { openOffice } from "../ui/office/open.js";
import { lettersOf, placeOf, shown } from "../ui/office/sheets.js";
import { textOf } from "../ui/office/text.js";
import { parse, under } from "../ui/office/xml.js";
import { fileOf, rels, zipped } from "./zipped.js";

const p = (text, own = "") => `<w:p><w:pPr>${own}</w:pPr><w:r><w:t>${text}</w:t></w:r></w:p>`;
const listed = (id, depth) => `<w:numPr><w:ilvl w:val="${depth}"/><w:numId w:val="${id}"/></w:numPr>`;
const code = (name) => (error) => error.code === name;

test("XML is read with its entities, data and empty elements", () => {
  const root = parse(`<?xml version="1.0"?><!-- <no> --><a:b x:id="1 &gt; 0" two='"'><c/>&#20320;&#x1F600;&amp;lt;<![CDATA[<d>]]></a:b>`);
  const [one] = root.kids;
  assert.deepEqual([one.name, one.at, one.kids.map((kid) => kid.name), one.text], ["b", { "x:id": "1 > 0", two: '"' }, ["c"], "你😀&lt;<d>"]);
});

test("a text document keeps headings, lists, tables, links and changes", async () => {
  const level = (n, format, text) => `<w:lvl w:ilvl="${n}"><w:start w:val="1"/><w:numFmt w:val="${format}"/><w:lvlText w:val="${text}"/></w:lvl>`;
  const file = zipped({
    "_rels/.rels": rels({ r1: ["officeDocument", "word/document.xml"] }),
    "word/_rels/document.xml.rels": rels({ r1: ["styles", "styles.xml"], r2: ["numbering", "/word/numbering.xml"], r3: ["hyperlink", "https://example.org/", true], r4: ["image", "media/a.png"] }),
    "word/styles.xml": `<w:styles><w:style w:styleId="H"><w:name w:val="heading 2"/></w:style><w:style w:styleId="Mine"><w:basedOn w:val="H"/></w:style></w:styles>`,
    "word/numbering.xml": `<w:numbering><w:abstractNum w:abstractNumId="7">${level(0, "decimal", "%1.")}${level(1, "lowerLetter", "%1.%2)")}</w:abstractNum><w:num w:numId="3"><w:abstractNumId w:val="7"/></w:num></w:numbering>`,
    "word/document.xml": `<w:document><w:body>${p("Limits", '<w:pStyle w:val="Mine"/>')}${p("one", listed(3, 0))}${p("inner", listed(3, 1))}${p("two", listed(3, 0))}
      <w:p><w:r><w:rPr><w:b/></w:rPr><w:t>Old </w:t></w:r><w:del><w:r><w:delText>gone</w:delText></w:r></w:del><w:ins><w:r><w:t>new </w:t></w:r></w:ins><w:hyperlink r:id="r3"><w:r><w:t>site</w:t></w:r></w:hyperlink></w:p>
      <w:tbl><w:tr><w:tc>${p("a|b")}</w:tc><w:tc>${p("c")}</w:tc></w:tr><w:tr><w:tc><w:tcPr><w:gridSpan w:val="2"/></w:tcPr>${p("d")}</w:tc></w:tr></w:tbl>
      <w:p><w:r><w:drawing><wp:docPr descr="A map"/><a:blip r:embed="r4"/></w:drawing></w:r></w:p></w:body></w:document>`,
  });
  const document = await openOffice(file);
  assert.equal(textOf(document), "## Limits\n\n1. one\n  1.a) inner\n2. two\n\nOld new site\n\n| a\\|b | c |\n| --- | --- |\n| d |\n\n(picture: A map)");
  assert.deepEqual(document.blocks[4].runs.map((run) => [run.bold, run.link]), [[true, undefined], [false, undefined], [false, "https://example.org/"]]);
  assert.equal(document.blocks.at(-1).part, "word/media/a.png");
});

test("a workbook gives values as they are shown, formulas and hidden sheets", async () => {
  const document = await openOffice(zipped({
    "_rels/.rels": rels({ r1: ["officeDocument", "xl/workbook.xml"] }),
    "xl/_rels/workbook.xml.rels": rels({ r1: ["worksheet", "worksheets/one.xml"], r2: ["worksheet", "worksheets/two.xml"], r3: ["sharedStrings", "sharedStrings.xml"], r4: ["styles", "styles.xml"] }),
    "xl/workbook.xml": `<workbook><sheets><sheet name="A &amp; B" r:id="r1"/><sheet name="Two" state="hidden" r:id="r2"/></sheets></workbook>`,
    "xl/sharedStrings.xml": `<sst><si><t>纸</t><rPh><t>zhi</t></rPh></si><si><r><t>Two </t></r><r><t>runs</t></r></si></sst>`,
    "xl/styles.xml": `<styleSheet><numFmts><numFmt numFmtId="200" formatCode="yyyy&quot;年&quot;m&quot;月&quot;"/></numFmts><cellXfs><xf numFmtId="0"/><xf numFmtId="10"/><xf numFmtId="200"/></cellXfs></styleSheet>`,
    "xl/worksheets/one.xml": `<worksheet><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="C1" t="s"><v>1</v></c></row><row r="3"><c r="A3"><f>1/8</f><v>0.125</v></c><c r="B3" s="1"><v>0.125</v></c><c r="C3" s="2"><v>46384</v></c><c r="D3" t="b"><v>1</v></c></row></sheetData></worksheet>`,
    "xl/worksheets/two.xml": `<worksheet><sheetData><row><c t="inlineStr"><is><t>x</t></is></c></row></sheetData></worksheet>`,
  }, "a.xlsx"));
  assert.equal(textOf(document), '=== Sheet "A & B": 3 rows, 4 columns ===\n\tA\tB\tC\tD\n1\t纸\t\tTwo runs\n3\t0.125 {=1/8}\t12.50%\t2026-12-28\tTRUE\n=== Sheet "Two" (hidden): 1 rows, 1 columns ===\n\tA\n1\tx');
  const [sheet] = document.sheets;
  assert.deepEqual(findCells(document.sheets, "RUNS"), [[0, 0, 2]]);
  assert.equal(cellsText(sheet, boxOf([2, 1], [0, 0])), "纸\t\n\t\n0.125\t12.50%");
  assert.equal(nameOf(boxOf([2, 1], [0, 0])), "A1:B3");
  const lefts = edges(sheet, 6);
  assert.deepEqual([lefts.length, columnAt(lefts, 0), columnAt(lefts, 90), columnAt(lefts, 9999)], [7, 0, 1, 5]);
});

test("numbers are shown in the way of their format", () => {
  const cases = [
    [0.1 + 0.2, "", "0.3"], [1234.5, "#,##0.00", "1,234.50"], [1e21, "General", "1e+21"], [0.5, "[h]:mm", "12:00"], [1.5, "[h]:mm", "36:00"], [1, "yyyy-mm-dd", "1900-01-01"],
    [61, "m/d/yy", "1900-03-01"], [46384.75, "yyyy-mm-dd hh:mm", "2026-12-28 18:00"], [-3, '0;[Red]"-"0', "-3"], [5, '0" days"', "5"],
  ];
  for (const [number, format, text] of cases) assert.equal(shown(number, format), text, `${number} ${format}`);
  assert.deepEqual([placeOf("AB12"), placeOf("x"), lettersOf(27), lettersOf(701), lettersOf(702)], [[11, 27], null, "AB", "ZZ", "AAA"]);
});

test("slides give titles, points and notes in their order", async () => {
  const shape = (type, text, own = "") => `<p:sp><p:nvSpPr><p:nvPr><p:ph${type ? ` type="${type}"` : ""}/></p:nvPr></p:nvSpPr><p:txBody><a:p><a:pPr ${own}/><a:r><a:t>${text}</a:t></a:r></a:p></p:txBody></p:sp>`;
  const slide = (...shapes) => `<p:sld><p:cSld><p:spTree>${shapes.join("")}</p:spTree></p:cSld></p:sld>`;
  const document = await openOffice(zipped({
    "_rels/.rels": rels({ r1: ["officeDocument", "ppt/presentation.xml"] }),
    "ppt/_rels/presentation.xml.rels": rels({ a: ["slide", "slides/slide1.xml"], b: ["slide", "slides/slide2.xml"] }),
    "ppt/presentation.xml": `<p:presentation><p:sldIdLst><p:sldId id="1" r:id="b"/><p:sldId id="2" r:id="a"/></p:sldIdLst></p:presentation>`,
    "ppt/slides/slide1.xml": slide(shape("title", "Last")),
    "ppt/slides/slide2.xml": slide(shape("ctrTitle", "First"), shape("", "Point"), shape("", "Below", 'lvl="1"'), shape("sldNum", "1")),
    "ppt/slides/_rels/slide2.xml.rels": rels({ n: ["notesSlide", "../notesSlides/n.xml"] }),
    "ppt/notesSlides/n.xml": `<p:notes>${shape("sldNum", "1")}${shape("body", "Say it")}</p:notes>`,
  }, "a.pptx"));
  assert.equal(textOf(document), "=== Slide 1 of 2: First ===\n- Point\n  - Below\n\nNotes: Say it\n\n=== Slide 2 of 2: Last ===");
});

test("what is no document says why", async () => {
  await assert.rejects(openOffice(fileOf(Buffer.from("looks like text"), "a.docx")), code("damaged"));
  await assert.rejects(openOffice(fileOf(Buffer.alloc(0), "a.docx")), code("damaged"));
  await assert.rejects(openOffice(fileOf(Buffer.concat([Buffer.from("d0cf11e0a1b11ae1", "hex"), Buffer.alloc(600)]), "a.xls")), code("locked"));
  await assert.rejects(openOffice(zipped({ "a.txt": "x" })), code("damaged"));
  assert.ok(under(parse(""), "nothing") === undefined);
});

test("long documents are cut, and told so", () => {
  const document = { kind: "word", blocks: Array.from({ length: 50 }, () => ({ kind: "text", runs: [{ text: "word" }] })) };
  assert.match(textOf(document, 20), /^word\n\nword[\s\S]*\(the rest of the document is left out\)$/);
});
