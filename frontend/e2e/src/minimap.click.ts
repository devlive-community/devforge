// The map of the whole file right of the text, and code taken as a picture.
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

import { choose, open, openFile } from "./app.ts";

const code = Array.from({ length: 300 }, (_, i) => (i % 5 === 4 ? "" : `  const value${i} = "text ${i}"; // note`)).join("\n");

/** How many colors other than one the map or picture has. */
const COLORS = `(canvas) => {
  const { data } = canvas.getContext("2d").getImageData(0, 0, canvas.width, canvas.height);
  const found = new Set();
  for (let i = 0; i < data.length; i += 4) if (data[i + 3] === 255) found.add(data[i] + " " + data[i + 1] + " " + data[i + 2]);
  return found.size;
}`;

test("the map shows the file in its colors and leads through it", async () => {
  const app = await open({ "long.js": code }, { settings: { "editor.minimap": true } });
  const { page } = app;
  try {
    await openFile(page, "long.js");
    const map = page.locator(".cm-df-minimap:visible");
    await map.waitFor({ timeout: 20_000 });
    const top = () => page.locator(".cm-scroller:visible").evaluate((scroller) => scroller.scrollTop);
    const mark = () => map.locator(".cm-df-minimap-mark").evaluate((at) => (at as HTMLElement).offsetTop);
    // Lines far below what is in sight have their colors too.
    await page.waitForFunction(
      `(() => { const canvas = document.querySelector(".cm-df-minimap canvas"); if (!canvas?.width) return false;
        const ratio = canvas.width / canvas.clientWidth; const y = Math.floor(600 * ratio);
        const { data } = canvas.getContext("2d").getImageData(0, y, canvas.width, Math.floor(60 * ratio));
        const found = new Set(); for (let i = 0; i < data.length; i += 4) if (data[i + 3] === 255) found.add(data[i] + "," + data[i + 1] + "," + data[i + 2]);
        return found.size >= 3; })()`,
      null,
      { timeout: 20_000 },
    );
    assert.equal(await top(), 0);
    await map.click({ position: { x: 20, y: 500 } });
    await page.waitForFunction(() => [...document.querySelectorAll(".cm-scroller")].some((scroller) => scroller.scrollTop > 1000));
    await page.waitForFunction(() => (document.querySelector<HTMLElement>(".cm-df-minimap-mark")?.offsetTop ?? 0) > 100);
    // Dragging the mark up to the top scrolls there.
    const box = (await map.boundingBox())!;
    const from = box.y + (await mark()) + 10;
    await page.mouse.move(box.x + 20, from);
    await page.mouse.down();
    await page.mouse.move(box.x + 20, from - 300, { steps: 5 });
    await page.mouse.move(box.x + 20, from - 700, { steps: 5 });
    await page.mouse.up();
    await page.waitForFunction(() => [...document.querySelectorAll(".cm-scroller")].every((scroller) => scroller.scrollTop === 0));
  } finally {
    await app.close();
  }
});

test("the selected lines are saved and copied as a picture", async () => {
  const app = await open({ "code.js": code }, {});
  const { page } = app;
  try {
    await openFile(page, "code.js");
    const text = page.locator(".cm-content:visible");
    await text.press("ControlOrMeta+Home");
    await text.press("Shift+ArrowDown");
    await text.press("Shift+ArrowDown");
    await text.press("Shift+ArrowDown");
    await choose(page, "Edit", "Copy as Picture…");
    const dialog = page.getByRole("dialog", { name: "Code as a Picture" });
    const picture = dialog.getByRole("img", { name: "Code as a Picture" });
    await picture.waitFor({ timeout: 20_000 });
    const height = () => picture.evaluate((canvas) => (canvas as HTMLCanvasElement).height);
    assert.ok((await picture.evaluate(`(${COLORS})(document.querySelector("[role=dialog] canvas"))`) as number) > 20);
    // Three lines, their name and the space around them, twice as large.
    assert.equal(await height(), 2 * (3 * 21 + 40 + 36 + 64));
    await dialog.getByRole("checkbox", { name: "Background" }).click();
    await dialog.getByRole("checkbox", { name: "File name" }).click();
    await page.waitForFunction((wanted) => document.querySelector<HTMLCanvasElement>("[role=dialog] canvas")?.height === wanted, 2 * (3 * 21 + 40));

    await dialog.getByRole("button", { name: "Save…" }).click();
    await page.getByText(/^Saved to .*code\.js\.png$/).first().waitFor({ timeout: 20_000 });
    const saved = join(app.project, "..", "home", "code.js.png");
    assert.ok(existsSync(saved) && readFileSync(saved).subarray(1, 4).toString() === "PNG");

    await page.context().grantPermissions(["clipboard-read", "clipboard-write"]);
    await text.press("ControlOrMeta+Home");
    await choose(page, "Edit", "Copy as Picture…");
    // Nothing is selected: the whole file, as far as a picture goes.
    await dialog.getByText("The picture shows 200 lines at most; 99 lines are left out").waitFor({ timeout: 20_000 });
    await dialog.getByRole("button", { name: "Copy Picture" }).click();
    await page.getByText("The picture was copied").first().waitFor({ timeout: 20_000 });
    assert.deepEqual(await page.evaluate(async () => (await navigator.clipboard.read()).flatMap((item) => item.types)), ["image/png"]);
  } finally {
    await app.close();
  }
});
