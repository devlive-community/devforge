// The project's tree: names longer than its window.
import assert from "node:assert/strict";
import { join } from "node:path";
import { test } from "node:test";

import { open } from "./app.ts";

test("a long name is shown whole, scrolled sideways", async () => {
  const name = `UserNotifySettingsControllerIntegration${"WithAVeryLongName".repeat(5)}Test.java`;
  const app = await open({ [name]: "class A {}\n", "b.txt": "b\n" });
  const { page } = app;
  try {
    const row = page.getByRole("treeitem", { name });
    await row.waitFor({ timeout: 30_000 });
    const sizes = await row.evaluate((element) => {
      const tree = element.closest('[role="tree"]');
      const label = [...element.querySelectorAll("span")].find((span) => span.textContent?.endsWith("Test.java") && span.children.length === 0);
      let scroller: Element | null = element;
      while (scroller && scroller.scrollWidth <= scroller.clientWidth) scroller = scroller.parentElement;
      const cut = label ? label.scrollWidth > label.clientWidth + 1 && getComputedStyle(label).overflow !== "visible" : true;
      if (scroller) scroller.scrollLeft = 200;
      return { cut, scrolled: scroller?.scrollLeft, scrolls: scroller !== null && (tree === scroller || tree?.contains(scroller) || scroller.contains(tree)) };
    });
    assert.deepEqual(sizes, { cut: false, scrolled: 200, scrolls: true });
    // The other rows are as wide, so that the one chosen is marked over the whole width.
    const [long, short] = await Promise.all([row.boundingBox(), page.getByRole("treeitem", { name: "b.txt" }).boundingBox()]);
    assert.ok(long && short && Math.abs(long.width - short.width) < 2, `${long?.width} and ${short?.width}`);
    if (process.env["CLICK_SHOTS"]) await page.screenshot({ path: join(process.env["CLICK_SHOTS"], "tree.png") });
  } finally {
    await app.close();
  }
});
