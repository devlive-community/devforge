// Fonts: a text set in them, and every character they have.
import assert from "node:assert/strict";
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

import { open } from "./app.ts";
import { fontOf } from "./font.ts";

const patient = { timeout: 20_000 };

test("a font shows a text in it, its characters and what it lacks", async () => {
  const app = await open({ "a.txt": "one\n" });
  const { page, project } = app;
  try {
    writeFileSync(join(project, "Squares.ttf"), fontOf("Test Squares", "ABCabc中"));
    writeFileSync(join(project, "broken.ttf"), "nothing of a font");
    await page.getByRole("treeitem", { name: "Squares.ttf" }).dblclick(patient);
    await page.getByText("Test Squares", { exact: true }).waitFor(patient);
    await page.getByText("Characters: 7").waitFor();
    // The one font is used: each of its letters is as wide as the others.
    const wide = await page.evaluate(() => {
      const face = [...document.fonts].find((one) => one.family.includes("df-font-"));
      const line = document.createElement("canvas").getContext("2d");
      if (!face || !line) return [];
      line.font = `100px ${face.family}`;
      return ["A", "c", "中"].map((letter) => Math.round(line.measureText(letter).width));
    });
    assert.deepEqual(wide, [70, 70, 70]);
    const text = page.getByRole("textbox", { name: "Text to show" });
    await text.fill("Abc中文");
    await page.getByText("Not in this font, shown in another: 文").waitFor();
    const find = page.getByRole("textbox", { name: "Character or U+0041" });
    await find.fill("U+4E2D");
    await page.getByRole("button", { name: "中 U+4E2D", pressed: true }).waitFor();
    await find.fill("Z");
    await page.getByText("Not in this font", { exact: true }).waitFor();

    await page.getByRole("treeitem", { name: "broken.ttf" }).dblclick();
    await page.getByText("This is not a font that can be shown").waitFor(patient);
  } finally {
    await app.close();
  }
});
