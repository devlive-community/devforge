// A language whose plugin is a manifest alone: its rules mark, run and tell of tests everywhere.
import assert from "node:assert/strict";
import { join } from "node:path";
import { test } from "node:test";

import type { Page } from "playwright-core";

import { choose, open } from "./app.ts";

const ID = "com.example.toy";
const TYPE = "org.devlive.devforge.platform.runConfigurationType";
const PLUGIN = {
  "plugin.toml": `schema = 1
[plugin]
id = "${ID}"
name = "plugin.name"
version = "1.0.0"
[compatibility]
platform = ">=0.3.0"

[[extensions."org.devlive.devforge.platform.language"]]
id = "toy"
product = "Toy Script"
extensions = [".toy"]
lineComments = ["#"]

[[extensions."${TYPE}"]]
id = "test"
title = "run.test"
places = [".toy"]
tests = true
folders = true

[extensions."${TYPE}".rules]
root = ["toy.sh"]
file = ["sh", "toy.sh", "{path}"]
folder = ["sh", "toy.sh", "{path}"]
lines = [{ pattern = '^test "(?<name>[^"]+)"', command = ["sh", "toy.sh", "{path}", "{name}"] }]
results = [
    { pattern = '^ok (?<name>.+)$', status = "passed" },
    { pattern = '^not ok (?<name>.+?)(?:: (?<message>.*))?$', status = "failed" },
]
`,
  "locales/en.json": JSON.stringify({ "plugin.name": "Toy", "run.test": "Toy tests" }),
};
const FILES = {
  "toy.sh": `echo "running $1 only: $2"
[ "$2" = subtracts ] || echo "ok adds"
[ "$2" = adds ] || { echo "not ok subtracts: 1 is not 2" >&2; exit 1; }
`,
  "tests/math.toy": `# toy\ntest "adds" {\n  1 + 1\n}\n\ntest "subtracts" {\n  2 - 1\n}\n`,
};
const patient = { timeout: 20_000 };
const shots = process.env.CLICK_SHOTS;
const row = (page: Page, name: string) => page.getByRole("tree").first().getByText(name, { exact: true });

test("a language is offered for scratch files by the name its plugin gives", async () => {
  const app = await open(FILES, { own: { [ID]: PLUGIN } });
  const { page } = app;
  try {
    await row(page, "tests").waitFor(patient);
    await choose(page, "File", "New Scratch File…");
    await page.locator("[role=dialog] input:focus").waitFor(patient);
    await page.keyboard.type("toy");
    await page.getByRole("option", { name: /Toy Script/ }).waitFor(patient);
    if (shots) await page.screenshot({ path: join(shots, "rule-language-scratch.png") });
    await page.keyboard.press("Enter");
    await page.getByRole("tab", { name: /scratch\.toy/ }).waitFor(patient);
  } finally {
    await app.close();
  }
});

test("tests of a language without code run from a line, a menu and a folder", async () => {
  const app = await open(FILES, { own: { [ID]: PLUGIN } });
  const { page } = app;
  const results = page.getByRole("tree", { name: "Tests" });
  try {
    // A folder: both tests are in the tree, and why one failed.
    await row(page, "tests").click({ button: "right" });
    await page.getByRole("menuitem", { name: "Run “tests”" }).click(patient);
    await results.getByText("subtracts").waitFor(patient);
    await results.getByText("adds").waitFor();
    await results.getByText("subtracts").click();
    await page.getByText("1 is not 2").first().waitFor();

    // One test, from inside it in the editor.
    await row(page, "tests").dblclick();
    await row(page, "math.toy").dblclick();
    await page.locator(".cm-content:visible .cm-line").filter({ hasText: "1 + 1" }).click({ button: "right", ...patient });
    await page.getByRole("menuitem", { name: "Run “adds”" }).click(patient);
    await page.getByText("running tests/math.toy only: adds").waitFor(patient);
    await results.getByText("adds").waitFor();
    assert.equal(await results.getByText("subtracts").count(), 0);
    if (shots) await page.screenshot({ path: join(shots, "rule-language.png") });

    // The mark beside a line runs that one.
    await page.locator(".cm-df-runPlace:visible").last().click();
    await page.getByRole("menuitem", { name: /^Run/ }).last().click();
    await page.getByText("running tests/math.toy only: subtracts").waitFor(patient);
  } finally {
    await app.close();
  }
});
