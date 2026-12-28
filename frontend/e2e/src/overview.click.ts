// The strip beside the text shows where the changes and the search results of a long file are.
import assert from "node:assert/strict";
import { test } from "node:test";

import { choose, open, openFile } from "./app.ts";

test("changes and search results are marked beside the text, and a click leads there", async () => {
  const lines = Array.from({ length: 300 }, (_, i) => `line ${i + 1}`);
  const app = await open({ "notes.txt": `${lines.join("\n")}\n` }, { git: true });
  const { page } = app;
  try {
    await openFile(page, "notes.txt");
    const strip = page.locator(".cm-df-overview:visible");
    const text = page.locator(".cm-content:visible");
    await strip.waitFor();
    await text.press("ControlOrMeta+Home");
    await page.keyboard.type("new ");
    await strip.locator(".cm-df-overview-modified").waitFor();

    await choose(page, "Edit", "Find…");
    await page.locator(".cm-search input[name=search]").pressSequentially("line 25");
    // `line 25` and `line 250` to `line 259`.
    const hits = strip.locator(".cm-df-overview-search");
    await hits.nth(1).waitFor();
    assert.equal(await hits.count(), 2);
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: `${process.env.CLICK_SHOTS}/overview.png` });
    const box = (await hits.last().boundingBox())!;
    await page.mouse.click(box.x + 2, box.y + 1);
    await page.locator(".cm-activeLine:visible", { hasText: "line 250" }).waitFor();

    const whole = (await strip.boundingBox())!;
    const [edge, scroller] = [whole.x, (await page.locator(".cm-scroller:visible").boundingBox())!];
    assert.ok(scroller.x + scroller.width <= edge + 1, "it covers nothing");
    await page.mouse.click(whole.x + 5, whole.y + whole.height / 2);
    await page.locator(".cm-line:visible", { hasText: /^line 150$/ }).waitFor();

    await page.locator(".cm-search button[name=close]").click();
    await hits.first().waitFor({ state: "detached" });
  } finally {
    await app.close();
  }
});
