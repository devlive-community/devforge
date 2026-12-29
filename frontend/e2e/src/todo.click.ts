// The window listing the notes left in the code.
import assert from "node:assert/strict";
import { test } from "node:test";
import { writeFile } from "node:fs/promises";
import { join } from "node:path";

import { open, openFile } from "./app.ts";

test("the TODO window lists the notes of the project and leads to them", async () => {
  const app = await open({
    "main.js": "let a = 1;\n// TODO: rename a\nlet todo = 2;\n",
    "web/page.html": "<p>hi</p>\n<!-- FIXME close the tag -->\n",
    "node_modules/lib/index.js": "// TODO not ours\n",
  });
  const { page } = app;
  const panel = page.getByRole("region", { name: "TODO", exact: true });
  const notes = panel.getByRole("option");
  try {
    await page.getByRole("button", { name: "TODO", exact: true }).click();
    await notes.nth(1).waitFor();
    assert.deepEqual(await notes.allInnerTexts().then((all) => all.map((text) => text.replace(/\s+/g, " ").trim())), ["2 TODO rename a", "2 FIXME close the tag"]);

    await notes.nth(1).click();
    await page.locator(".cm-activeLine:visible", { hasText: "FIXME" }).waitFor();

    // A file written elsewhere shows up by itself.
    await writeFile(join(app.project, "new.txt"), "TODO brand new\n");
    await panel.getByRole("option", { name: /brand new/ }).waitFor();

    await panel.getByRole("textbox").fill("rename");
    await panel.getByRole("option", { name: /brand new/ }).waitFor({ state: "detached" });
    assert.equal(await notes.count(), 1);
    await page.keyboard.press("Enter");
    await page.locator(".cm-activeLine:visible", { hasText: "TODO: rename a" }).waitFor();
  } finally {
    await app.close();
  }
});

test("the words are marked in the text and beside it, and follow the settings", async () => {
  const lines = Array.from({ length: 200 }, (_, i) => (i === 149 ? "// HACK here" : i === 1 ? "// TODO: first" : `let a${i} = ${i};`));
  const app = await open({ "main.js": `${lines.join("\n")}\n` }, { settings: { "editor.todoWords": ["TODO", "HACK"] } });
  const { page } = app;
  try {
    await openFile(page, "main.js");
    const marked = page.locator(".cm-df-todo:visible");
    await marked.first().waitFor();
    assert.deepEqual(await marked.allInnerTexts(), ["TODO"]);
    const strip = page.locator(".cm-df-overview:visible .cm-df-overview-note");
    await strip.nth(1).waitFor();
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: `${process.env.CLICK_SHOTS}/todo.png` });
    const box = (await strip.nth(1).boundingBox())!;
    await page.mouse.click(box.x + 2, box.y + 1);
    await page.locator(".cm-activeLine:visible", { hasText: "HACK here" }).waitFor();
    await page.keyboard.press("End");
    await page.keyboard.type(" TODO");
    await page.locator(".cm-activeLine:visible .cm-df-todo", { hasText: "TODO" }).waitFor();
  } finally {
    await app.close();
  }
});
