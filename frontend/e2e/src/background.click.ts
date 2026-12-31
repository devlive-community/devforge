// What works in the background says what it does, and asks only the project it works for.
import assert from "node:assert/strict";
import { test } from "node:test";

import { open } from "./app.ts";

const WITHOUT = { without: ["java-jdt", "java-debug"] };

test("an import waiting for a choice of Java says so", async () => {
  // The build lies in a folder of the project, as that of an app for Android may.
  const app = await open({ "package.json": "{}", "android/settings.gradle": "rootProject.name = 'shop'\n", "android/build.gradle": "" }, WITHOUT);
  const { page } = app;
  try {
    const use = page.getByRole("button", { name: /^Use / });
    await use.waitFor();
    await page.getByRole("button", { name: /background task/i }).click();
    const panel = page.getByRole("dialog", { name: "Background tasks" });
    await panel.getByText(/^Waiting for you to choose the Java runtime/).waitFor();
    // Other tasks may be there, too.
    const task = panel.getByRole("listitem").filter({ hasText: /Waiting for you to choose the Java runtime/ });
    await task.getByRole("button", { name: "Show details" }).click();
    await panel.locator("pre, [class*=font-mono]").getByText(/^Waiting for you to choose/).waitFor();
  } finally {
    await app.close();
  }
});

test("a project without Java is not asked about it", async () => {
  const app = await open({ "package.json": "{}", "src/index.js": "export const a = 1;\n" }, WITHOUT);
  const { page } = app;
  try {
    await page.getByRole("treeitem", { name: "package.json" }).dblclick();
    await page.locator(".cm-content").waitFor();
    await page.waitForTimeout(4000);
    assert.equal(await page.getByText(/need Java/).count(), 0);
  } finally {
    await app.close();
  }
});
