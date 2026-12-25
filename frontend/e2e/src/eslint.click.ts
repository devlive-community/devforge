// A project's own ESLint: asked for before it runs, then its findings and fixes.
import assert from "node:assert/strict";
import { test } from "node:test";

import { choose, open, openFile } from "./app.ts";

// Answers as ESLint does; the project would have the real one installed.
const ESLINT = `
const fs = require("node:fs");
class ESLint {
  async isPathIgnored() { return false; }
  async lintFiles([path]) {
    const text = fs.readFileSync(path, "utf8");
    const messages = [...text.matchAll(/\\bvar\\b/g)].map((m) => {
      const before = text.slice(0, m.index).split("\\n");
      const column = before.at(-1).length + 1;
      return { ruleId: "no-var", severity: 2, message: "Unexpected var, use let or const instead.",
        line: before.length, column, endLine: before.length, endColumn: column + 3,
        fix: { range: [m.index, m.index + 3], text: "let" } };
    });
    return [{ messages }];
  }
}
module.exports = { ESLint };
`;

test("a project's ESLint checks its files once it is allowed", async () => {
  const app = await open({
    "package.json": '{ "name": "shop" }\n',
    "eslint.config.js": "module.exports = [];\n",
    "node_modules/eslint/package.json": '{ "name": "eslint", "main": "index.js" }\n',
    "node_modules/eslint/index.js": ESLINT,
    "a.vue": "<script>\nvar one = 1;\nvar two = 2;\n</script>\n",
  });
  const { page } = app;
  const wrong = page.locator(".cm-lintRange-error:visible");
  try {
    await openFile(page, "a.vue");
    const ask = page.getByText("brings tools of its own");
    await ask.waitFor({ timeout: 30_000 });
    assert.equal(await wrong.count(), 0, "nothing runs before it is allowed");
    await page.getByRole("button", { name: "Allow", exact: true }).click();
    await ask.waitFor({ state: "detached" });
    await wrong.first().waitFor({ timeout: 30_000 });
    assert.deepEqual(await wrong.allTextContents(), ["var", "var"]);

    await wrong.first().click();
    await choose(page, "Edit", "Show Quick Fixes…");
    await page.getByText("Fix all ESLint problems in the file").click();
    await page.locator(".cm-line:visible", { hasText: "let two = 2;" }).waitFor();
    await page.locator(".cm-line:visible", { hasText: "let one = 1;" }).waitFor();
    await wrong.first().waitFor({ state: "detached" });

    // The answer is remembered.
    await app.reload();
    await page.locator(".cm-line:visible", { hasText: "let two = 2;" }).waitFor();
    assert.equal(await ask.count(), 0);
    await page.locator(".cm-df-hl-keyword:visible", { hasText: "script" }).first().waitFor();
  } finally {
    await app.close();
  }
});
