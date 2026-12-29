// Indented code has guides, and brackets have the color of their depth, unless turned off.
import assert from "node:assert/strict";
import { test } from "node:test";

import { choose, open, openFile } from "./app.ts";

const CODE = `class A {
  int size(int[] list) {
    if (list == null) {
      return max(0, min(1, 2)); // (

    }
    return list.length;
  }
}
`;

test("the block of the cursor and the depth of brackets are seen", async () => {
  const app = await open({ "A.java": CODE, "notes.txt": "a (b)\n    c\n" });
  const { page } = app;
  try {
    await openFile(page, "A.java");
    const line = (text: string) => page.locator(".cm-line:visible", { hasText: text });
    await line("return max").click();
    const at = (text: string) => line(text).evaluate((el) => (el as HTMLElement).style.getPropertyValue("--df-guides"));
    await page.locator(".cm-df-guides-active:visible", { hasText: "return max" }).waitFor();
    assert.equal(await at("return max"), "3");
    assert.equal(await at("int size"), "1");
    assert.equal(await page.locator(".cm-df-guides-active:visible").count(), 2);
    const brackets = await line("return max").locator("[class*=cm-df-bracket-]").evaluateAll((all) => all.map((el) => `${el.textContent}${el.className.at(-1)}`));
    // The class, the method and the block are around these; the one in the comment is plain.
    assert.deepEqual(brackets, ["(0", "(1", ")1", ")0"]);
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: `${process.env.CLICK_SHOTS}/guides.png` });

    await openFile(page, "notes.txt");
    await page.locator(".cm-df-guides:visible", { hasText: "c" }).waitFor();
    assert.equal(await page.locator("[class*=cm-df-bracket-]:visible").count(), 0);

    await page.getByRole("tab", { name: "A.java" }).click();
    await choose(page, "File", "Settings…");
    const dialog = page.getByRole("dialog");
    await dialog.getByText("Editor", { exact: true }).first().click();
    await dialog.getByRole("switch", { name: "Show indent guides" }).click();
    await dialog.getByRole("switch", { name: "Color brackets by depth" }).click();
    await page.keyboard.press("Escape");
    await page.locator(".cm-df-guides:visible").first().waitFor({ state: "detached" });
    await page.locator("[class*=cm-df-bracket-]:visible").first().waitFor({ state: "detached" });
  } finally {
    await app.close();
  }
});
