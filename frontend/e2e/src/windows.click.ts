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
        const text = (await region.innerText()).replace(title, "").trim();
        const controls = await region.getByRole("button").count();
        assert.ok(text !== "" || controls > 1, `${title} is empty`);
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
