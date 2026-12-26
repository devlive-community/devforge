// The Translations window: texts of several languages beside each other, and keys in code.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

import { open, openFile, toolWindow } from "./app.ts";

test("translations are filled in beside each other, and code leads to them", async () => {
  const app = await open({
    "messages.properties": "hello=Hello\nbye=Good bye\n",
    "messages_de.properties": "bye=Auf Wiedersehen\n",
    "page.html": '<p th:text="#{hello}">x</p>\n',
  });
  const { page } = app;
  const german = () => readFileSync(join(app.project, "messages_de.properties"), "utf8");
  const until = async (done: () => boolean) => {
    for (let i = 0; i < 100 && !done(); i++) await page.waitForTimeout(100);
    assert.ok(done(), german());
  };
  try {
    await toolWindow(page, "Translations");
    const table = page.getByRole("table", { name: "messages" });
    await table.getByRole("cell", { name: "hello de", exact: true }).getByText("Missing").waitFor();
    await page.getByText("2 keys, 1 text missing").waitFor();

    await table.getByRole("cell", { name: "hello de", exact: true }).click();
    await page.keyboard.type("Grüß Gott");
    await page.keyboard.press("Enter");
    await table.getByText("Grüß Gott").waitFor();
    await until(() => german() === "hello=Grüß Gott\nbye=Auf Wiedersehen\n");
    await page.getByText("2 keys, 0 texts missing").waitFor();

    await page.getByRole("button", { name: "Add Key" }).click();
    const dialog = page.getByRole("dialog");
    await dialog.getByLabel("Key").fill("hello");
    await dialog.getByRole("button", { name: "Add", exact: true }).click();
    await dialog.getByText("The key hello is there already").waitFor();
    await dialog.getByLabel("Key").fill("thanks");
    await dialog.getByLabel("Text (Default)").fill("Thank you");
    await dialog.getByRole("button", { name: "Add", exact: true }).click();
    await dialog.waitFor({ state: "detached" });
    await table.getByRole("cell", { name: "thanks de", exact: true }).getByText("Missing").waitFor();

    await page.getByRole("button", { name: "Add Language" }).click();
    await page.getByRole("dialog").getByRole("textbox").fill("zh-CN");
    await page.getByRole("dialog").getByRole("button", { name: "Add", exact: true }).click();
    await table.getByRole("columnheader", { name: "zh_CN" }).waitFor();
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: join(process.env.CLICK_SHOTS, "translations.png") });

    // The new file moves the page down in the tree, which could happen between two clicks.
    await page.getByRole("treeitem", { name: "messages_zh_CN.properties" }).waitFor();
    // A key in a page leads to its texts.
    await openFile(page, "page.html");
    const key = page.locator(".cm-line:visible", { hasText: "#{hello}" }).getByText("hello").first();
    const told = page.locator(".cm-tooltip").getByText("Grüß Gott");
    // The page may still be read when it is pointed at first: then there is nothing to tell yet.
    for (let i = 0; i < 10 && !(await told.isVisible()); i++) {
      await page.mouse.move(0, 0);
      await key.hover();
      await told.waitFor({ timeout: 2_000 }).catch(() => {});
    }
    await told.waitFor();
  } finally {
    await app.close();
  }
});
