// Files saved without being asked for: when the user turns away, after a pause, and never over
// what something else wrote.
import assert from "node:assert/strict";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

import { open, openFile } from "./app.ts";

const FILES = { "a.txt": "one\n", "b.txt": "two\n" };

function reader(project: string) {
  const read = (name: string) => readFileSync(join(project, name), "utf8");
  const until = async (name: string, text: string) => {
    for (const end = Date.now() + 8_000; read(name) !== text && Date.now() < end; ) await new Promise((resolve) => setTimeout(resolve, 50));
    assert.equal(read(name), text);
  };
  return { read, until };
}

test("a file is saved when the user turns to something else", async () => {
  const app = await open(FILES);
  const { page } = app;
  const { read, until } = reader(app.project);
  try {
    await openFile(page, "a.txt");
    await page.keyboard.type("1");
    await page.waitForTimeout(2_000);
    assert.equal(read("a.txt"), "one\n", "a pause alone saves nothing");
    // Another part of the window.
    await page.getByPlaceholder("Search files").click();
    await until("a.txt", "one1\n");
    await page.getByLabel("Modified").waitFor({ state: "detached" });
    // Another window.
    await page.locator(".cm-content:visible").focus();
    await page.keyboard.type("2");
    await page.evaluate(() => window.dispatchEvent(new Event("blur")));
    await until("a.txt", "one12\n");
    // Another tab, and closing one asks nothing.
    await page.keyboard.type("3");
    await openFile(page, "b.txt");
    await until("a.txt", "one123\n");
    await page.keyboard.type("x");
    await page.getByRole("button", { name: "Close b.txt" }).click();
    await page.getByRole("tab", { name: "b.txt" }).waitFor({ state: "detached" });
    assert.equal(await page.getByRole("dialog").count(), 0);
    assert.equal(read("b.txt"), "twox\n");
  } finally {
    await app.close();
  }
});

test("what something else wrote is not replaced, and the user is told", async () => {
  const app = await open(FILES);
  const { page } = app;
  const { read } = reader(app.project);
  try {
    await openFile(page, "a.txt");
    await page.keyboard.type(" mine");
    // The core has it: before that, the file would be read anew and the text put into it.
    await page.getByLabel("Modified").waitFor();
    writeFileSync(join(app.project, "a.txt"), "theirs\n");
    await page.getByPlaceholder("Search files").click();
    await page.getByText("a.txt was not saved automatically").waitFor();
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: `${process.env.CLICK_SHOTS}/autosave-conflict.png`, animations: "disabled" });
    assert.equal(read("a.txt"), "theirs\n");
    // Closing the tab asks, as nothing decided for the user.
    await page.getByRole("button", { name: "Close a.txt" }).click();
    await page.getByRole("dialog").getByRole("button", { name: "Save", exact: true }).click();
    await page.getByRole("tab", { name: "a.txt" }).waitFor({ state: "detached" });
    assert.equal(read("a.txt"), "one mine\n");
  } finally {
    await app.close();
  }
});

test("a file is saved after a pause when that is wanted", async () => {
  const app = await open(FILES, { settings: { "editor.autoSave": "pause" } });
  const { page } = app;
  const { until } = reader(app.project);
  try {
    await openFile(page, "a.txt");
    await page.keyboard.type("1");
    await until("a.txt", "one1\n");
    await page.keyboard.type("2");
    await until("a.txt", "one12\n");
  } finally {
    await app.close();
  }
});

test("a save that comes late leaves alone what is typed in since", async () => {
  const app = await open({ ...FILES, ".editorconfig": "[*]\ninsert_final_newline = true\n" });
  const { page } = app;
  const { read, until } = reader(app.project);
  try {
    // Open already when a.txt is left, as it also is from the first click of a double one.
    await openFile(page, "b.txt");
    await openFile(page, "a.txt");
    await page.keyboard.type("1");
    // As on a busy machine: the save for leaving a.txt reaches the core while b.txt is typed in.
    // It is let go at once, as what follows waits for it, and sent on later.
    let through = 0;
    await page.route("**/send", async (route) => {
      const request = route.request();
      if (!request.postData()?.includes("documents/saveUnasked")) return route.continue();
      await route.fulfill({ status: 204 });
      await new Promise((done) => setTimeout(done, 2_500));
      const answer = await page.request.post(request.url(), { data: request.postDataBuffer() ?? "", headers: await request.allHeaders() });
      assert.ok(answer.ok(), String(answer.status()));
      through += 1;
    });
    await openFile(page, "b.txt");
    await page.keyboard.press("ControlOrMeta+a");
    await page.keyboard.type("x");
    assert.equal(through, 0, "typed before the save came");
    await until("a.txt", "one1\n");
    await page.waitForTimeout(1_000);
    assert.ok(through > 0);
    assert.equal(read("b.txt"), "two\n");
  } finally {
    await app.close();
  }
});
