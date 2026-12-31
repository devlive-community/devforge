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

test("JSON translations are renamed with the code that names them, and unknown keys are told", async () => {
  const app = await open({
    "src/locales/en.json": '{\n  "order": {\n    "paid": "Paid"\n  }\n}\n',
    "src/locales/zh-CN.json": '{\n  "order": {}\n}\n',
    "src/a.ts": 'import i18n from "i18n";\n\nexport const paid = i18n.t("order.paid");\nexport const gone = i18n.t("order.gone");\n',
  });
  const { page } = app;
  const read = (path: string) => readFileSync(join(app.project, path), "utf8");
  const until = async (path: string, wanted: string) => {
    for (let i = 0; i < 100 && read(path) !== wanted; i++) await page.waitForTimeout(100);
    assert.equal(read(path), wanted);
  };
  try {
    await toolWindow(page, "Translations");
    const table = page.getByRole("table", { name: "locales" });
    await table.getByRole("cell", { name: "order.paid zh-CN", exact: true }).click();
    await page.keyboard.type("已付");
    await page.keyboard.press("Enter");
    await until("src/locales/zh-CN.json", '{\n  "order": {\n    "paid": "已付"\n  }\n}\n');

    await page.getByRole("button", { name: "Rename order.paid" }).click();
    const dialog = page.getByRole("dialog");
    await dialog.getByText("Also change 1 place in code").waitFor();
    await dialog.getByRole("textbox", { name: "New key" }).fill("order.done");
    await dialog.getByRole("button", { name: "Rename", exact: true }).click();
    await dialog.waitFor({ state: "detached" });
    await until("src/locales/en.json", '{\n  "order": {\n    "done": "Paid"\n  }\n}\n');
    await until("src/a.ts", 'import i18n from "i18n";\n\nexport const paid = i18n.t("order.done");\nexport const gone = i18n.t("order.gone");\n');

    await page.getByRole("button", { name: "Uses of order.done in Code" }).click();
    await page.getByRole("dialog").getByRole("button", { name: /i18n\.t\("order\.done"\)/ }).click();
    const wrong = page.locator(".cm-lintRange-warning", { hasText: "order.gone" });
    await wrong.waitFor();
    const told = page.locator(".cm-diagnostic", { hasText: "No language has the key order.gone" });
    // Findings that come anew just then take what is told of them away.
    for (let i = 0; i < 5 && !(await told.isVisible()); i++) {
      await page.mouse.move(0, 0);
      await wrong.hover();
      await told.waitFor({ timeout: 2_000 }).catch(() => {});
    }
    await told.waitFor();
  } finally {
    await app.close();
  }
});
