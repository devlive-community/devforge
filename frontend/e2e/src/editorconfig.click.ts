// The rules of a project's .editorconfig: while typing, as files are saved, and in the file itself.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

import type { Page } from "playwright-core";

import { open, openFile } from "./app.ts";

const RULES = "root = true\n\n[*]\nindent_style = space\nindent_size = 2\ninsert_final_newline = true\ntrim_trailing_whitespace = true\n\n[*.txt]\nindent_style = tab\nend_of_line = crlf\n";

function reader(project: string) {
  return async (name: string, text: string) => {
    const read = () => readFileSync(join(project, name), "utf8");
    for (const end = Date.now() + 8_000; read() !== text && Date.now() < end; ) await new Promise((resolve) => setTimeout(resolve, 50));
    assert.equal(read(), text);
  };
}

/** Indents the empty line of the cursor, once the editor was told that this is done with `by`. */
async function indent(page: Page, by: string): Promise<void> {
  const line = page.locator(".cm-activeLine:visible").first();
  for (let left = 40; ; left -= 1) {
    await page.keyboard.press("Tab");
    const now = await line.textContent();
    if (now === by) return;
    assert.ok(left > 0, `indented by ${JSON.stringify(now)}`);
    await page.keyboard.press("Shift+Tab");
    await page.waitForTimeout(200);
  }
}

test("files are written as the .editorconfig of their project says", async () => {
  const app = await open({ ".editorconfig": RULES, "a.json": "{}", "b.txt": "one\ntwo" });
  const { page } = app;
  const until = reader(app.project);
  try {
    // A tab in one, two spaces in the other; spaces at the ends of lines go, a line end comes.
    await openFile(page, "b.txt");
    await page.keyboard.press("ControlOrMeta+End");
    await page.keyboard.press("Enter");
    await indent(page, "\t");
    await page.keyboard.type("three  ");
    await page.keyboard.press("ControlOrMeta+s");
    await until("b.txt", "one\r\ntwo\r\n\tthree\r\n");
    await page.getByLabel("Modified").waitFor({ state: "detached" });
    // The cursor is where it was, not on the line that came.
    await page.keyboard.type("!");
    await page.keyboard.press("ControlOrMeta+s");
    await until("b.txt", "one\r\ntwo\r\n\tthree!\r\n");

    await openFile(page, "a.json");
    await page.keyboard.press("ControlOrMeta+a");
    await page.keyboard.type("1");
    await page.keyboard.press("Enter");
    await indent(page, "  ");
    await page.keyboard.type("2");
    await page.keyboard.press("ControlOrMeta+s");
    await until("a.json", "1\n  2\n");

    // Rules changed in the editor hold for files that are open.
    await openFile(page, ".editorconfig");
    await page.keyboard.press("ControlOrMeta+a");
    await page.keyboard.type("[*]\nindent_size = 6\n");
    await page.keyboard.press("Escape");
    await page.keyboard.press("ControlOrMeta+s");
    await page.getByLabel("Modified").waitFor({ state: "detached" });
    await openFile(page, "a.json");
    await page.keyboard.press("ControlOrMeta+a");
    await page.keyboard.type("1");
    await page.keyboard.press("Enter");
    await indent(page, " ".repeat(6));
    await page.keyboard.type("2");
    await page.keyboard.press("ControlOrMeta+s");
    await until("a.json", "1\n      2");
  } finally {
    await app.close();
  }
});

test("an .editorconfig is completed and explained, and made from a template", async () => {
  const app = await open({ "a.txt": "" });
  const { page } = app;
  try {
    await page.getByRole("treeitem", { name: "a.txt" }).click({ button: "right" });
    await page.getByRole("menuitem", { name: "New", exact: true }).hover();
    await page.getByRole("menuitem", { name: ".editorconfig", exact: true }).click();
    await page.getByRole("tab", { name: ".editorconfig", selected: true }).waitFor();
    await page.locator(".cm-content:visible").getByText("root").waitFor();
    await page.locator(".cm-content:visible").click();
    await page.keyboard.press("ControlOrMeta+End");
    await page.keyboard.type("end");
    const list = page.locator(".cm-tooltip-autocomplete");
    await list.getByText("end_of_line").waitFor();
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: `${process.env.CLICK_SHOTS}/editorconfig.png` });
    await page.waitForTimeout(150);
    await page.keyboard.press("Enter");
    await page.keyboard.press("Control+Space");
    await list.getByText("crlf", { exact: true }).click();
    await page.locator(".cm-line:visible").getByText("end_of_line = crlf").waitFor();
    await page.locator(".cm-line:visible").getByText("charset").first().hover();
    await page.locator(".cm-tooltip-hover").getByText("The encoding a file is saved in").waitFor();
  } finally {
    await app.close();
  }
});
