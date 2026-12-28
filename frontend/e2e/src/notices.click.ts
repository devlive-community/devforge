// The notifications that went away, from the bell in the status bar.
import assert from "node:assert/strict";
import { join } from "node:path";
import { test } from "node:test";

import { choose, open } from "./app.ts";

test("a notification that went away is found again and copied", async () => {
  const { page, close } = await open({ "a.txt": "a\n" });
  try {
    const bar = page.getByRole("contentinfo", { name: "Status bar" });
    await page.evaluate(() => {
      Object.assign(navigator.clipboard, { writeText: async (text: string) => void Object.assign(globalThis, { copied: text }) });
    });
    // Without a repository both say so.
    await choose(page, "VCS", "Push");
    const shown = page.getByRole("status").filter({ hasText: /\w/ }).first();
    await shown.waitFor();
    await shown.getByRole("button", { name: "Close" }).click();
    await choose(page, "VCS", "Push");
    await bar.getByRole("button", { name: "Notifications" }).click();
    const list = page.getByRole("dialog", { name: "Notifications" });
    await list.getByText("2 times").waitFor();
    if (process.env.SHOTS) await page.screenshot({ path: join(process.env.SHOTS, "notices.png") });
    await list.getByRole("button", { name: "Copy" }).click();
    await list.getByRole("button", { name: "Copied" }).waitFor();
    const copied = await page.evaluate(() => (globalThis as unknown as { copied: string }).copied);
    assert.equal(copied, await list.getByRole("listitem").first().locator("[data-selectable] > div").first().textContent());
    await list.getByRole("button", { name: "Clear all" }).click();
    await list.getByText("Nothing was shown yet").waitFor();
  } finally {
    await close();
  }
});
