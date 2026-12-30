// CI files: the jobs a workflow names complete, are checked and lead to where they are.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

import { open, openFile } from "./app.ts";

const patient = { timeout: 20_000 };

const workflow = [
  "on: push",
  "jobs:",
  "  build:",
  "    runs-on: ubuntu-latest",
  "    outputs:",
  "      tag: v1",
  "    steps: []",
  "  test:",
  "    needs: biuld",
  "    runs-on: ubuntu-latest",
  "    steps:",
  "      - run: echo",
  "",
].join("\n");

test("a workflow's jobs complete, are checked and lead to where they are", async () => {
  const app = await open({ ".github/workflows/ci.yml": workflow, ".gitlab-ci.yml": "stages: [compile]\nbuild:\n  stage: compil\n  script: make\n" });
  const { page } = app;
  const path = join(app.project, ".github/workflows/ci.yml");
  const saved = async (part: RegExp) => {
    await page.keyboard.press("ControlOrMeta+s");
    for (let i = 0; i < 100 && !part.test(readFileSync(path, "utf8")); i += 1) await page.waitForTimeout(100);
    assert.match(readFileSync(path, "utf8"), part);
  };
  try {
    await openFile(page, ".gitlab-ci.yml");
    const editor = page.locator(".cm-content:visible").first();
    await editor.locator(".cm-lintRange-error", { hasText: /^compil$/ }).waitFor(patient);

    // Folders with one folder in them may be shown as one.
    const file = page.getByRole("treeitem", { name: /(^|[^-])ci\.yml/ });
    for (const folder of [".github", "workflows"]) {
      if (!(await file.isVisible())) await page.getByRole("treeitem", { name: folder }).last().dblclick();
      await page.waitForTimeout(500);
    }
    await file.dblclick();
    await page.getByRole("tab", { name: /(^|[^-])ci\.yml/ }).waitFor(patient);
    const wrong = editor.locator(".cm-lintRange-error", { hasText: "biuld" });
    await wrong.waitFor(patient);
    // The text may still move while its colors come: what is under the mouse then is another place.
    const told = page.getByText("There is no job biuld").first();
    for (const end = Date.now() + patient.timeout; !(await told.isVisible()); ) {
      assert.ok(Date.now() < end, "the problem is not told");
      await page.mouse.move(0, 0);
      await wrong.hover();
      await told.waitFor({ timeout: 2_000 }).catch(() => {});
    }

    await editor.locator(".cm-line", { hasText: "needs: biuld" }).click();
    await page.keyboard.press("End");
    for (let i = 0; i < 5; i += 1) await page.keyboard.press("Backspace");
    await page.keyboard.type("bu");
    await page.getByRole("option", { name: /^build/ }).first().click(patient);
    await editor.locator(".cm-line", { hasText: "- run: echo" }).click();
    await page.keyboard.press("End");
    await page.keyboard.type(" ${{ needs.build.outputs.");
    await page.getByRole("option", { name: /^tag/ }).first().click(patient);
    await saved(/needs: build\n[^]*- run: echo \$\{\{ needs\.build\.outputs\.tag/);
    await wrong.waitFor({ state: "detached", ...patient });

    const used = editor.locator(".cm-line", { hasText: "needs: build" });
    await used.getByText("build").last().click({ modifiers: ["ControlOrMeta"] });
    await page.locator(".cm-activeLine", { hasText: /^ {2}build:$/ }).waitFor(patient);
  } finally {
    await app.close();
  }
});
