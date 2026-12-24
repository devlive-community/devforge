// Going back to files shown lately and to bookmarked lines.
import assert from "node:assert/strict";
import { test } from "node:test";

import { choose, open } from "./app.ts";

test("recent files and bookmarks lead back, and bookmarks move with their code", async () => {
  const app = await open({ "one.txt": "first\nsecond\nthird\n", "two.txt": "alpha\nbeta\n" });
  const { page } = app;
  const tab = (name: string) => page.getByRole("tab", { name: new RegExp(`^${name}`) });
  const row = (name: RegExp) => page.getByRole("dialog").getByRole("option", { name });
  try {
    await page.getByRole("treeitem", { name: "one.txt" }).dblclick();
    await page.locator(".cm-line:visible", { hasText: "third" }).click();
    await choose(page, "Navigate", "Toggle Bookmark");
    await page.locator(".cm-df-bookmark:visible", { hasText: "3" }).waitFor();
    await page.locator(".cm-line:visible", { hasText: "first" }).click();
    await page.keyboard.press("Home");
    await page.keyboard.type("zero\n");
    await page.locator(".cm-df-bookmark:visible", { hasText: "4" }).waitFor();

    await page.getByRole("treeitem", { name: "two.txt" }).dblclick();
    await page.locator(".cm-line:visible", { hasText: "alpha" }).waitFor();

    // The list starts on the file before this one, so Enter goes back to it.
    await choose(page, "Navigate", "Recent Files…");
    await row(/two\.txt/).waitFor();
    assert.equal(await row(/one\.txt/).getAttribute("aria-selected"), "true");
    await page.getByRole("button", { name: "Edited only" }).click();
    await row(/two\.txt/).waitFor({ state: "detached" });
    await page.keyboard.press("Enter");
    await page.locator(".cm-line:visible", { hasText: "zero" }).waitFor();
    assert.equal(await tab("one.txt").getAttribute("aria-selected"), "true");

    await page.getByRole("treeitem", { name: "two.txt" }).dblclick();
    await choose(page, "Navigate", "Bookmarks…");
    await row(/one\.txt:4.*third/).waitFor();
    await page.keyboard.press("Enter");
    await page.locator(".cm-activeLine:visible", { hasText: "third" }).waitFor();

    await choose(page, "Navigate", "Bookmarks…");
    await page.getByRole("dialog").getByRole("button", { name: "Remove bookmark" }).click();
    await page.getByText(/^No bookmarks yet/).waitFor();
    await page.keyboard.press("Escape");
    await page.locator(".cm-df-bookmark").waitFor({ state: "detached" });
  } finally {
    await app.close();
  }
});
