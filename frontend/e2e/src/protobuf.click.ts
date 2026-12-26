// Protocol Buffers files: a type of another file completes with its import and leads to its
// declaration.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

import { open, openFile } from "./app.ts";

const patient = { timeout: 60_000 };

test("a message of another file completes with its import and leads there", async () => {
  const app = await open({
    "order.proto": 'syntax = "proto3";\npackage shop.v1;\n\nmessage Order {\n  int64 id = 1;\n  Missing gone = 2;\n\n}\n',
    "pay/money.proto": 'syntax = "proto3";\npackage pay;\n\n// An amount.\nmessage Money {\n  int64 cents = 1;\n}\n',
  });
  const { page } = app;
  try {
    await openFile(page, "order.proto", 7);
    const editor = page.locator(".cm-content").first();
    await editor.locator(".cm-df-hl-type", { hasText: "Order" }).waitFor(patient);
    await editor.locator(".cm-lintRange-error", { hasText: "Missing" }).waitFor(patient);
    await page.keyboard.type("  Mon");
    await page.getByRole("option", { name: /Money/ }).first().click(patient);
    await page.keyboard.type("total = 3;");
    await page.keyboard.press("ControlOrMeta+s");
    const path = join(app.project, "order.proto");
    for (let i = 0; i < 100 && !readFileSync(path, "utf8").includes("total"); i += 1) await page.waitForTimeout(100);
    assert.match(readFileSync(path, "utf8"), /package shop\.v1;\n\nimport "pay\/money\.proto";\n[^]*  pay\.Money total = 3;/);

    // Once the new line is colored, the answers are of the text as it is.
    const used = page.locator(".cm-line", { hasText: "total" }).locator(".cm-df-hl-type", { hasText: "Money" });
    await used.waitFor(patient);
    await used.click({ modifiers: ["ControlOrMeta"] });
    await page.getByRole("tab", { name: "money.proto" }).waitFor(patient);
  } finally {
    await app.close();
  }
});
