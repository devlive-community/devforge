// Every tool window and every settings page opens and shows something.
import assert from "node:assert/strict";
import { test } from "node:test";

import { choose, open, settled } from "./app.ts";

test("every tool window opens and closes", async () => {
  const app = await open({ "notes.txt": "one\n" });
  const { page } = app;
  try {
    for (const side of ["Left tool windows", "Right tool windows"]) {
      const stripe = page.getByRole("navigation", { name: side });
      await stripe.getByRole("button").first().waitFor();
      for (const button of await stripe.getByRole("button").all()) {
        const title = (await button.getAttribute("aria-label")) ?? "";
        const region = page.getByRole("region", { name: title, exact: true });
        if ((await region.count()) === 0) await button.click();
        await region.waitFor();
        await settled(page);
        // A plugin's window may still load its module.
        const filled = async () =>
          (await region.innerText()).replace(title, "").trim() !== "" || (await region.getByRole("button").count()) > 1;
        for (let i = 0; i < 100 && !(await filled()); i += 1) await page.waitForTimeout(100);
        assert.ok(await filled(), `${title} is empty`);
        await button.click();
        await region.waitFor({ state: "detached" });
      }
    }
  } finally {
    await app.close();
  }
});

test("every settings page opens", async () => {
  const app = await open({ "notes.txt": "one\n" });
  const { page } = app;
  try {
    await choose(page, "File", "Settings…");
    const dialog = page.getByRole("dialog", { name: "Settings" });
    const pages = dialog.getByRole("navigation").getByRole("button");
    await pages.first().waitFor();
    let before = "";
    for (const entry of await pages.all()) {
      await entry.click();
      await settled(page);
      const shown = await dialog.innerText();
      assert.notEqual(shown, before, `${await entry.innerText()} shows the page before it`);
      before = shown;
    }
  } finally {
    await app.close();
  }
});

test("a dialog fits the smallest window, its buttons included", async () => {
  const app = await open({ "notes.txt": "one\n" });
  const { page } = app;
  try {
    const height = 480;
    await page.getByRole("navigation", { name: "Right tool windows" }).getByRole("button", { name: "AI Agent", exact: true }).click();
    await page.getByRole("button", { name: "MCP servers" }).click();
    const dialog = page.getByRole("dialog", { name: "MCP servers" });
    await dialog.waitFor();
    // The welcome window's smallest size.
    await page.setViewportSize({ width: 720, height });
    await settled(page);
    for (const [what, part] of [
      ["the dialog", dialog],
      ["its button", dialog.getByRole("button", { name: "Connect all" })],
    ] as const) {
      const box = await part.boundingBox();
      assert.ok(box && box.y >= 0 && box.y + box.height <= height, `${what} is cut off: ${JSON.stringify(box)}`);
    }
  } finally {
    await app.close();
  }
});
