// The Logs window: a large log filtered by level and text, followed as it grows, and a stack
// frame that leads to the code.
import assert from "node:assert/strict";
import { appendFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

import { open } from "./app.ts";

test("a large log is filtered by level and text and followed as it grows", async () => {
  const app = await open({ "src/main/java/demo/App.java": "package demo;\n\nclass App {\n    void run() {}\n}\n", "app.log": "INFO first\n" });
  const { page } = app;
  const patient = { timeout: 60_000 };
  try {
    const path = join(app.project, "app.log");
    const lines: string[] = [];
    for (let i = 0; i < 300_000; i += 1) lines.push(`2026-12-26 10:00:00.000  INFO 1 --- [main] demo.App : request ${i} was answered`);
    lines[150_000] = "2026-12-26 10:00:00.000 ERROR 1 --- [main] demo.App : request failed\njava.lang.IllegalStateException: no\n\tat demo.App.run(App.java:4)";
    writeFileSync(path, `${lines.join("\n")}\n`);

    await page.getByRole("treeitem", { name: "app.log" }).click({ button: "right" });
    await page.getByRole("menuitem", { name: "Open in Log Viewer" }).click();
    const log = page.getByRole("log", { name: "Logs" });
    // The end is shown, and what is written next.
    await log.getByText("request 299999 was answered").waitFor(patient);
    appendFileSync(path, "2026-12-26 10:00:01.000  WARN 1 --- [main] demo.App : low on disk\n");
    await log.getByText("low on disk").waitFor(patient);
    assert.ok((await log.locator("[data-level]").count()) < 300, "only what is in sight is there");

    await page.getByRole("combobox", { name: "Least level shown" }).click();
    await page.getByRole("option", { name: "Errors only" }).click();
    await page.getByText("app.log: 3 of 300,003 lines").waitFor(patient);
    await log.getByText("request failed").waitFor(patient);
    await page.getByRole("textbox", { name: "Filter lines" }).or(page.getByRole("searchbox", { name: "Filter lines" })).fill("nothing like this");
    await page.getByText("No line matches the filter").waitFor(patient);
    await page.getByRole("textbox", { name: "Filter lines" }).or(page.getByRole("searchbox", { name: "Filter lines" })).fill("");

    await log.getByRole("link", { name: "App.java:4" }).click(patient);
    await page.getByRole("tab", { name: "App.java" }).waitFor(patient);
  } finally {
    await app.close();
  }
});
