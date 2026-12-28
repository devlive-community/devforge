// The Scripts window: a makefile's target, a justfile's recipe with arguments and a package's
// script run from one list, and a makefile is indented with tabs.
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

import { open, openFile } from "./app.ts";

const patient = { timeout: 60_000 };
const posix = process.platform !== "win32";

test("targets, recipes and package scripts are listed and run", { skip: !posix && "make is not on every Windows computer" }, async () => {
  const programs = mkdtempSync(join(tmpdir(), "devforge-click-just-"));
  writeFileSync(join(programs, "just"), '#!/bin/sh\necho "just was given $#: $*"\n', { mode: 0o755 });
  const app = await open(
    {
      Makefile: "# Greets\ngreet:\n\t@echo hello from make\n",
      justfile: "# Ships it\nship version:\n    echo {{version}}\n",
      "web/package.json": '{\n  "name": "web",\n  "scripts": {\n    "hello": "node -e \\"console.log(6 * 7)\\""\n  }\n}\n',
      "node_modules/other/Makefile": "hidden:\n\techo no\n",
    },
    { programs },
  );
  const { page } = app;
  try {
    await page.getByRole("navigation", { name: "Right tool windows" }).getByRole("button", { name: "Scripts", exact: true }).click(patient);
    const tree = page.getByRole("tree", { name: "Scripts" });
    await tree.getByRole("treeitem", { name: /greet/ }).waitFor(patient);
    assert.equal(await tree.getByText("hidden").count(), 0, "a dependency's makefile is not the project's");

    await tree.getByRole("treeitem", { name: /greet/ }).dblclick();
    await page.getByText("hello from make").first().waitFor(patient);

    await tree.getByRole("treeitem", { name: /ship/ }).dblclick();
    await page.getByRole("dialog").waitFor();
    await page.keyboard.press("Escape");
    await page.getByRole("dialog").waitFor({ state: "detached" });
    await tree.getByRole("treeitem", { name: /ship/ }).dblclick();
    await page.getByRole("textbox", { name: "Arguments" }).fill('"1 0"');
    await page.keyboard.press("Enter");
    await page.getByText("just was given 4: --justfile justfile ship 1 0").first().waitFor(patient);

    // What is looked for is shown even in a closed file.
    await tree.getByRole("treeitem", { name: "web/package.json" }).click();
    await tree.getByRole("treeitem", { name: /hello/ }).waitFor({ state: "detached" });
    await page.getByRole("searchbox", { name: "Filter scripts" }).fill("HELLO");
    await tree.getByRole("treeitem", { name: /greet/ }).waitFor({ state: "detached" });
    await tree.getByRole("treeitem", { name: /hello/ }).dblclick();
    // A line of its own, though what npm says before it may be drawn together with it.
    await page.getByText(/^42$/m).first().waitFor(patient);
  } finally {
    await app.close();
    rmSync(programs, { recursive: true, force: true });
  }
});

test("a makefile is indented with tabs though the settings say spaces", async () => {
  const app = await open({ Makefile: "all:" });
  const { page } = app;
  try {
    await openFile(page, "Makefile");
    const editor = page.locator(".cm-content").first();
    await editor.click();
    await page.keyboard.press("ControlOrMeta+End");
    await page.keyboard.press("Enter");
    await page.keyboard.press("Tab");
    await page.keyboard.type("echo one");
    await page.keyboard.press("ControlOrMeta+s");
    const path = join(app.project, "Makefile");
    for (let i = 0; i < 100 && !readFileSync(path, "utf8").includes("one"); i += 1) await page.waitForTimeout(100);
    assert.match(readFileSync(path, "utf8"), /^all:\r?\n\techo one/);
  } finally {
    await app.close();
  }
});
