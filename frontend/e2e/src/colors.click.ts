// Colors in the text: a swatch before each, and another chosen from it.
import assert from "node:assert/strict";
import { join } from "node:path";
import { test } from "node:test";

import { open } from "./app.ts";

test("a color is changed from its swatch, and undone in one step", async () => {
  const app = await open({
    "page.css": "#add { color: #FF8800; border: 1px solid rgb(0 128 0 / 0.5); }\na:hover { background: red }\n",
    "theme.json": '{ "accent": "#12ab34", "note": "see #123456" }\n',
  });
  const { page } = app;
  const shown = page.locator(".cm-content:visible");
  const swatch = (color: string) => page.getByRole("button", { name: `Change the color ${color}`, exact: true });
  try {
    await page.getByRole("treeitem", { name: "page.css" }).dblclick();
    await swatch("#FF8800").waitFor();
    assert.equal(await page.locator(".cm-df-color:visible").count(), 3);
    // Every name is as the browser has it.
    const fill = await swatch("red").locator("span").evaluate((dom) => getComputedStyle(dom).backgroundColor);
    assert.equal(fill, "rgb(255, 0, 0)");

    await swatch("#FF8800").click();
    const picker = page.getByRole("dialog", { name: "Color", exact: true });
    await picker.getByRole("textbox", { name: "Color as text" }).waitFor();
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: join(process.env.CLICK_SHOTS, "colors.png") });
    const shade = await picker.getByRole("slider", { name: "Saturation and brightness" }).boundingBox();
    if (!shade) throw new Error("the picker has no place");
    // Dragged across to the corner without any color, which is one change.
    await page.mouse.move(shade.x + shade.width - 2, shade.y + 2);
    await page.mouse.down();
    await page.mouse.move(shade.x + shade.width / 2, shade.y + 40, { steps: 8 });
    await page.mouse.move(shade.x - 20, shade.y + shade.height + 20, { steps: 8 });
    await page.mouse.up();
    await shown.getByText("#000000").waitFor();
    // Another way to write it, then one typed.
    await picker.getByRole("button", { name: "HSL" }).click();
    await shown.getByText("hsl(0, 0%, 0%)").or(shown.getByText("hsl(32, 0%, 0%)")).waitFor();
    await picker.getByRole("textbox", { name: "Color as text" }).fill("teal");
    await page.keyboard.press("Enter");
    await swatch("teal").waitFor();
    await page.keyboard.press("Escape");
    await picker.waitFor({ state: "detached" });
    await page.locator(".cm-line:visible").first().click();
    for (let step = 0; step < 3; step += 1) await page.keyboard.press("ControlOrMeta+z");
    await swatch("#FF8800").waitFor();

    // With keys, from the opacity of the one that lets through.
    await swatch("rgb(0 128 0 / 0.5)").click();
    await picker.getByRole("slider", { name: "Opacity" }).focus();
    await page.keyboard.press("Shift+ArrowRight");
    await swatch("rgb(0 128 0 / 0.6)").waitFor();
    await page.keyboard.press("Escape");

    await page.getByRole("treeitem", { name: "theme.json" }).dblclick();
    await swatch("#12ab34").waitFor();
    assert.equal(await page.locator(".cm-df-color:visible").count(), 1);
  } finally {
    await app.close();
  }
});
