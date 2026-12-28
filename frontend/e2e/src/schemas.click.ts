// YAML and JSON files by a schema of the project: checked, completed and explained.
import { test } from "node:test";

import { open, openFile } from "./app.ts";

const patient = { timeout: 60_000 };

const schema = {
  type: "object",
  properties: {
    name: { type: "string", description: "What it is called" },
    jobs: {
      type: "object",
      additionalProperties: {
        type: "object",
        properties: {
          "runs-on": { enum: ["linux", "macos"], description: "Where it runs" },
          steps: { type: "array", items: { type: "object", properties: { run: { type: "string" }, with: { type: "object" } } } },
        },
      },
    },
  },
};

test("a YAML file is checked and completed by the schema it names", async () => {
  const app = await open({
    "flow.yaml": "# yaml-language-server: $schema=./flow.schema.json\nname: 5\njobs:\n  build:\n    \n",
    "flow.schema.json": JSON.stringify(schema),
  });
  const { page } = app;
  try {
    await openFile(page, "flow.yaml", 5);
    const editor = page.locator(".cm-content").first();
    await editor.locator(".cm-lintRange-warning", { hasText: "5" }).waitFor(patient);
    await editor.locator(".cm-line").nth(4).click();
    await page.keyboard.press("End");
    await page.keyboard.type("runs");
    await page.getByRole("option", { name: /runs-on/ }).first().click(patient);
    await editor.locator(".cm-line", { hasText: /^ {4}runs-on: $/ }).waitFor(patient);
    await page.keyboard.type("m");
    await page.getByRole("option", { name: /macos/ }).first().click(patient);
    await editor.locator(".cm-line", { hasText: /^ {4}runs-on: macos$/ }).waitFor(patient);
    await page.keyboard.press("Enter");
    await page.keyboard.type("st");
    await page.getByRole("option", { name: /steps/ }).first().click(patient);
    await editor.locator(".cm-line", { hasText: /^ {6}- $/ }).waitFor(patient);
    await page.keyboard.type("ru");
    await page.getByRole("option", { name: /run/ }).first().click(patient);
    await editor.locator(".cm-line", { hasText: /^ {6}- run: $/ }).waitFor(patient);
    await editor.locator(".cm-df-hl-property", { hasText: "runs-on" }).hover();
    await page.getByText("Where it runs").first().waitFor(patient);
  } finally {
    await app.close();
  }
});

test("a JSON file is completed by the schema it names", async () => {
  const app = await open({
    "flow.json": '{\n  "$schema": "./flow.schema.json",\n  \n  "jobs": {}\n}\n',
    "flow.schema.json": JSON.stringify(schema),
  });
  const { page } = app;
  try {
    await openFile(page, "flow.json", 3);
    const editor = page.locator(".cm-content").first();
    await editor.locator(".cm-line").nth(2).click();
    await page.keyboard.press("End");
    await page.keyboard.type('"na');
    await page.getByRole("option", { name: /name/ }).first().click(patient);
    await editor.locator(".cm-line", { hasText: /^ {2}"name": "",$/ }).waitFor(patient);
    await page.keyboard.type("x");
    await editor.locator(".cm-line", { hasText: /^ {2}"name": "x",$/ }).waitFor(patient);
  } finally {
    await app.close();
  }
});
