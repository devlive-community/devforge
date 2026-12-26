// TOML files by a schema of the project, and the files their values name.
import { test } from "node:test";

import { open, openFile } from "./app.ts";

const patient = { timeout: 60_000 };

const schema = {
  properties: {
    server: {
      type: "object",
      properties: {
        port: { type: "integer", description: "Where it listens" },
        mode: { enum: ["fast", "safe"] },
        log: { type: "string" },
      },
    },
  },
};

test("a TOML file is colored, checked and completed by its schema", async () => {
  const app = await open({
    "app.toml": '#:schema ./app.schema.json\n[server]\nport = "x"\nmode = \n\nlog = "notes.md"\n[server]\n',
    "app.schema.json": JSON.stringify(schema),
    "notes.md": "# Notes\n",
  });
  const { page } = app;
  try {
    await openFile(page, "app.toml", 4);
    const editor = page.locator(".cm-content").first();
    await editor.locator(".cm-df-hl-type", { hasText: "server" }).first().waitFor(patient);
    // The schema's problem and the table given twice.
    await editor.locator(".cm-lintRange-warning", { hasText: '"x"' }).waitFor(patient);
    await editor.locator(".cm-lintRange-error", { hasText: "server" }).waitFor(patient);
    await editor.locator(".cm-line", { hasText: "mode = " }).click();
    await page.keyboard.type('"');
    await page.getByRole("option", { name: /safe/ }).first().click(patient);
    await editor.locator(".cm-line", { hasText: /^mode = "safe"$/ }).waitFor(patient);
    await editor.locator(".cm-df-hl-string", { hasText: "notes.md" }).click({ modifiers: ["ControlOrMeta"] });
    await page.getByRole("tab", { name: "notes.md" }).waitFor(patient);
  } finally {
    await app.close();
  }
});
