// Opening, changing and saving files with the mouse and the keyboard.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

import { choose, open, openFile, slow } from "./app.ts";

test("a typed change is undone, redone, saved, and there after opening the project again", async () => {
  const app = await open({ "notes.txt": "one\ntwo\n" });
  const { page } = app;
  try {
    await openFile(page, "notes.txt");
    const text = page.locator(".cm-content");
    await page.keyboard.type("zero ");
    await text.getByText("zero").waitFor();
    await choose(page, "Edit", "Undo");
    await text.getByText("zero").waitFor({ state: "detached" });
    await choose(page, "Edit", "Redo");
    await text.getByText("zero").waitFor();
    // A line break is the editor's own change, which the browser cannot undo.
    await page.keyboard.press("End");
    await page.keyboard.press("Enter");
    await page.keyboard.type("half");
    const lines = page.locator(".cm-line");
    assert.equal(await lines.count(), 4);
    for (let i = 0; i < 4 && (await lines.count()) > 3; i += 1) {
      await choose(page, "Edit", "Undo");
      await page.waitForTimeout(200);
    }
    assert.deepEqual(await lines.allTextContents(), ["onezero ", "two", ""]);
    await choose(page, "File", "Save All");
    const saved = () => readFileSync(join(app.project, "notes.txt"), "utf8");
    for (let i = 0; i < 100 && !saved().includes("zero"); i += 1) await page.waitForTimeout(50);
    assert.match(saved(), /zero/);
    await app.reload();
    await text.getByText("zero").waitFor();
  } finally {
    await app.close();
  }
});

test("what was typed just before saving is saved too", async () => {
  const app = await open({ "notes.txt": "one\n" });
  const { page } = app;
  try {
    await openFile(page, "notes.txt");
    await slow(page, 100);
    const saved = () => readFileSync(join(app.project, "notes.txt"), "utf8");
    for (const [word, save] of [
      ["menu", () => choose(page, "File", "Save All")],
      ["keys", () => page.keyboard.press("ControlOrMeta+s")],
    ] as const) {
      await page.keyboard.type(word);
      await save();
      for (let i = 0; i < 100 && !saved().includes(word); i += 1) await page.waitForTimeout(50);
      assert.match(saved(), new RegExp(word));
    }
  } finally {
    await app.close();
  }
});

test("closing a tab right after saving what was typed does not ask", async () => {
  const app = await open({ "notes.txt": "one\n" });
  const { page } = app;
  try {
    for (const [word, save] of [
      ["menu", () => choose(page, "File", "Save All")],
      ["keys", () => page.keyboard.press("ControlOrMeta+s")],
    ] as const) {
      await openFile(page, "notes.txt");
      await slow(page, 300);
      await page.keyboard.type(word);
      await save();
      await page.getByRole("button", { name: "Close notes.txt" }).click();
      await page.locator(".cm-content").waitFor({ state: "detached" });
      assert.equal(await page.getByRole("dialog").count(), 0);
      assert.match(readFileSync(join(app.project, "notes.txt"), "utf8"), new RegExp(word));
      await page.unroute("**/send");
    }
  } finally {
    await app.close();
  }
});

test("closing a tab right after typing asks about the change if nothing is saved by itself", async () => {
  const app = await open({ "notes.txt": "one\n" }, { settings: { "editor.autoSave": "off" } });
  const { page } = app;
  try {
    await openFile(page, "notes.txt");
    await slow(page, 100);
    await page.keyboard.type("typed");
    await page.getByRole("button", { name: "Close notes.txt" }).click();
    const dialog = page.getByRole("dialog");
    await dialog.getByRole("button", { name: "Save", exact: true }).click();
    await page.getByRole("tab", { name: "notes.txt" }).waitFor({ state: "detached" });
    assert.match(readFileSync(join(app.project, "notes.txt"), "utf8"), /typed/);
  } finally {
    await app.close();
  }
});

test("a menu opened with the mouse takes the keys, and gives them back", async () => {
  const app = await open({ "notes.txt": "one\n" });
  const { page } = app;
  try {
    await openFile(page, "notes.txt");
    const edit = page.getByRole("menubar").getByRole("menuitem", { name: "Edit", exact: true });
    await edit.click();
    await page.getByRole("menu").waitFor();
    await page.keyboard.press("ArrowDown");
    await page.keyboard.press("Escape");
    await page.getByRole("menu").waitFor({ state: "detached" });
    await page.keyboard.type("typed ");
    await page.locator(".cm-content").getByText("typed").waitFor();
  } finally {
    await app.close();
  }
});

test("search everywhere opens the file it finds", async () => {
  const app = await open({ "src/deep/Hidden.sql": "select 1;\n" });
  const { page } = app;
  try {
    await choose(page, "Navigate", "File…");
    const dialog = page.getByRole("dialog");
    await dialog.getByRole("textbox").fill("hidden");
    await dialog.getByText("Hidden.sql").first().waitFor();
    await page.keyboard.press("Enter");
    await page.getByRole("tab", { name: "Hidden.sql" }).first().waitFor();
    await page.locator(".cm-content").getByText("select").waitFor();
  } finally {
    await app.close();
  }
});

test("elements and brackets are deleted with all that is in them", async () => {
  const app = await open({ "page.xml": "<a>\n  <b>one</b>\n  <c>two</c>\n</a>\n" });
  const { page } = app;
  try {
    await openFile(page, "page.xml", 2);
    // Both names of a pair are marked, so its structure has arrived.
    await page.keyboard.press("Home");
    await page.keyboard.press("ArrowRight");
    await page.locator(".cm-df-matchingTag").nth(1).waitFor();
    await page.locator(".cm-line").nth(2).click();
    await page.keyboard.press("End");
    await page.keyboard.press("Shift+ArrowUp");
    await page.keyboard.press("Shift+ArrowUp");
    await page.keyboard.press("Backspace");
    await page.locator(".cm-line").nth(3).waitFor({ state: "detached" });
    assert.deepEqual(await page.locator(".cm-line").allTextContents(), ["<a>", "</a>", ""]);
  } finally {
    await app.close();
  }
});

test("a template of one's own is typed, and code is surrounded", async () => {
  const app = await open({ "Main.java": "class Main {\n    void run() {\n        go();\n        stop();\n    }\n}\n" });
  const { page } = app;
  try {
    await openFile(page, "Main.java", 3);
    const text = async () => (await page.locator(".cm-line").allTextContents()).join("\n");
    const shows = async (part: string) => {
      for (let i = 0; i < 100 && !(await text()).includes(part); i += 1) await page.waitForTimeout(100);
      assert.ok((await text()).includes(part), await text());
    };
    // Both statements, with the lines' ends.
    await page.keyboard.press("Home");
    await page.keyboard.press("Shift+ArrowDown");
    await page.keyboard.press("Shift+End");
    await choose(page, "Edit", "Surround With…");
    await page.getByRole("option", { name: "try / finally" }).click();
    await shows("        try {\n            go();\n            stop();\n        } finally {\n");

    await choose(page, "File", "Settings…");
    const settings = page.getByRole("dialog", { name: "Settings" });
    await settings.getByRole("button", { name: "Templates", exact: true }).click();
    await settings.getByLabel("Abbreviation").fill("logi");
    await settings.getByLabel("File types").fill("java");
    await settings.getByLabel("Template text").fill("log.info($MESSAGE);");
    await settings.getByText("A $ is not closed").waitFor();
    await settings.getByLabel("Template text").fill("log.info($MESSAGE$);$END$");
    await settings.getByRole("button", { name: "Save", exact: true }).click();
    await settings.getByRole("option", { name: "logi" }).waitFor();
    await settings.getByRole("button", { name: "Close" }).click();
    // The cursor is in the empty `finally`.
    await page.locator(".cm-line").nth(6).click();
    await page.keyboard.type("logi");
    await page.keyboard.press("Tab");
    await shows("            log.info();");
    await page.keyboard.type("1");
    await shows("            log.info(1);");
  } finally {
    await app.close();
  }
});

test("JSON, YAML and XML files are reformatted, and one with errors says so", async () => {
  const app = await open({
    "a.json": '{"a":1,"b":[1,2]}',
    "b.yml": "jobs:\n    steps:\n        - run: |\n              make\n          env:\n              A:   1\n",
    "c.xml": "<a><b>x</b></a>",
    "d.json": '{"a" 1}',
  });
  const { page } = app;
  try {
    const text = async () => (await page.locator(".cm-line:visible").allTextContents()).join("\n");
    const formatted = async (file: string, expected: string) => {
      await openFile(page, file);
      await choose(page, "Edit", "Reformat Code");
      for (let i = 0; i < 100 && (await text()) !== expected; i += 1) await page.waitForTimeout(100);
      assert.equal(await text(), expected);
    };
    await formatted("a.json", '{\n  "a": 1,\n  "b": [1, 2]\n}\n');
    await formatted("b.yml", "jobs:\n  steps:\n    - run: |\n        make\n      env:\n        A: 1\n");
    await formatted("c.xml", "<a>\n    <b>x</b>\n</a>\n");
    await openFile(page, "d.json");
    await choose(page, "Edit", "Reformat Code");
    await page.getByText("The file has syntax errors; fix them before formatting it").first().waitFor();
    assert.equal(await text(), '{"a" 1}');
  } finally {
    await app.close();
  }
});

test("lines are commented out, copied, moved and deleted", async () => {
  const app = await open({ "run.sh": "one\ntwo\n", "notes.txt": "a\n" });
  const { page } = app;
  const lines = (...expected: string[]) =>
    page.waitForFunction((text) => [...document.querySelectorAll(".cm-line")].map((line) => line.textContent).join("|") === text, expected.join("|"));
  try {
    await openFile(page, "run.sh", 1);
    await choose(page, "Edit", "Toggle Line Comment");
    await lines("# one", "two", "");
    await choose(page, "Edit", "Toggle Line Comment");
    await lines("one", "two", "");
    await choose(page, "Edit", "Duplicate Line");
    await lines("one", "one", "two", "");
    await choose(page, "Edit", "Move Line Down");
    await lines("one", "two", "one", "");
    await choose(page, "Edit", "Delete Line");
    await lines("one", "two", "");
    // What is done in another field are not the editor's.
    await page.getByPlaceholder("Search files").click();
    await choose(page, "Edit", "Duplicate Line");
    await page.waitForTimeout(300);
    await lines("one", "two", "");
  } finally {
    await app.close();
  }
});

test("lines are sorted and joined, and a name is written in another style", async () => {
  const app = await open({ "a.txt": "userName\nb\na\nb\n" });
  const { page } = app;
  try {
    await openFile(page, "a.txt");
    const text = () => page.locator(".cm-content").evaluate((content) => [...content.querySelectorAll(".cm-line")].map((line) => line.textContent));
    const pick = (name: string) => choose(page, "Edit", `Lines and Names > ${name}`);
    await page.locator(".cm-line", { hasText: "userName" }).click();
    await pick("Switch Naming Style");
    await pick("Switch Naming Style");
    await page.locator(".cm-line", { hasText: "user_name" }).waitFor();
    await page.keyboard.press("ArrowLeft");
    await pick("Sort Lines");
    await page.waitForTimeout(100);
    assert.deepEqual(await text(), ["a", "b", "b", "user_name", ""]);
    await pick("Remove Duplicate Lines");
    await page.waitForTimeout(100);
    assert.deepEqual(await text(), ["a", "b", "user_name", ""]);
    await page.locator(".cm-line").first().click();
    await pick("Join Lines");
    await page.waitForTimeout(100);
    assert.deepEqual(await text(), ["a b", "user_name", ""]);
  } finally {
    await app.close();
  }
});
