// The title bar of the project view: New, the opened file, folders and options.
import assert from "node:assert/strict";
import { test } from "node:test";

import type { Page } from "playwright-core";

import { open } from "./app.ts";

const FILES = {
  ".gitignore": "build/\n",
  "src/main/java/com/example/shop/Shop.java": "package com.example.shop;\nclass Shop {}\n",
  "src/main/java/com/example/shop/order/Order.java": "package com.example.shop.order;\nclass Order {}\n",
  "build/out.txt": "built\n",
  "a.txt": "four",
  "b.md": "# title\n",
};

const tree = (page: Page) => page.getByRole("tree").first();
const row = (page: Page, name: string) => tree(page).getByText(name, { exact: true });
const title = (page: Page, name: string) => page.getByRole("region", { name: "Project" }).getByRole("button", { name, exact: true });
const shots = process.env.CLICK_SHOTS;

async function option(page: Page, ...names: string[]) {
  await title(page, "Options").click();
  for (const name of names) await page.getByRole("menuitemcheckbox", { name, exact: true }).or(page.getByRole("menuitem", { name, exact: true })).click();
}

test("folders are opened, closed and led to from the title bar", async () => {
  const app = await open(FILES, { without: ["java-jdt", "java-debug"] });
  const { page } = app;
  try {
    await row(page, "src").click();
    await title(page, "Expand Selected").click();
    // Packages that only hold another share a row.
    await row(page, "com.example.shop").waitFor();
    await row(page, "Order.java").dblclick();
    await page.getByRole("tab", { name: /Order\.java/ }).waitFor();
    if (shots) await page.screenshot({ path: `${shots}/tree-title.png` });
    await title(page, "Collapse All").click();
    await row(page, "com.example.shop").waitFor({ state: "hidden" });
    await title(page, "Select Opened File").click();
    await tree(page).getByRole("treeitem", { selected: true }).getByText("Order.java", { exact: true }).waitFor();
  } finally {
    await app.close();
  }
});

test("options change what the tree shows at once, and stay", async () => {
  const app = await open(FILES, { without: ["java-jdt", "java-debug"] });
  const { page } = app;
  try {
    await row(page, "build").waitFor();
    await option(page, "Show Excluded Folders");
    await row(page, "build").waitFor({ state: "hidden" });
    await option(page, "Show File Details");
    await tree(page).getByText(/^4 byte, /).waitFor();
    await option(page, "Folders First");
    await page.waitForFunction(() => document.querySelector('[role="treeitem"][aria-level="2"]')?.textContent?.startsWith(".gitignore"));
    await title(page, "Options").click();
    assert.equal(await page.getByRole("menuitemcheckbox", { name: "Show File Details" }).getAttribute("aria-checked"), "true");
    await page.getByRole("menuitem", { name: "Sort By" }).hover();
    await page.getByRole("menuitemcheckbox", { name: "Type", exact: true }).waitFor();
    if (shots) await page.screenshot({ path: `${shots}/tree-options.png` });
    await page.keyboard.press("Escape");
    await option(page, "Always Select Opened File");
    await row(page, "a.txt").dblclick();
    await row(page, "b.md").dblclick();
    await page.getByRole("tab", { name: /b\.md/, selected: true }).waitFor();
    await page.getByRole("tab", { name: /a\.txt/ }).click();
    await tree(page).getByRole("treeitem", { selected: true }).getByText("a.txt", { exact: true }).waitFor();
  } finally {
    await app.close();
  }
});

test("New in the title bar finds a kind of file and makes it in the selected folder", async () => {
  const app = await open(FILES, { without: ["java-jdt", "java-debug"] });
  const { page } = app;
  try {
    await row(page, "src").dblclick();
    await title(page, "New…").click();
    if (shots) await page.screenshot({ path: `${shots}/tree-new.png` });
    await page.getByRole("textbox", { name: "Find a kind of file" }).fill("fold");
    await page.keyboard.press("Enter");
    await page.getByRole("dialog").getByRole("textbox").fill("docs");
    await page.keyboard.press("Enter");
    await row(page, "docs").waitFor();
  } finally {
    await app.close();
  }
});
