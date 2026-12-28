// Run configurations that have others do something: what runs first, files of environment
// variables, and a group that starts several together.
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

import { open } from "./app.ts";

const patient = { timeout: 60_000 };
const node = (name: string, script: string) =>
  `name = "${name}"\ntype = "org.devlive.devforge.platform/command"\n\n[options]\nprogram = "node"\narguments = ["-e", ${JSON.stringify(script)}]\n`;

test("a configuration waits for another, takes a file's variables, and starts in a group", async () => {
  const app = await open({
    ".env": "GREETING=from the file\n",
    ".devforge/run/Make.toml": node("Make", "setTimeout(() => require('fs').writeFileSync('made', 'built first'), 4000)"),
    ".devforge/run/Api.toml": node("Api", "process.stdout.write(require('fs').readFileSync('made', 'utf8') + ', ' + process.env.GREETING + '\\n'); setTimeout(() => {}, 60000)"),
    ".devforge/run/Web.toml": node("Web", "process.stdout.write('web is up\\n'); setTimeout(() => {}, 60000)"),
  });
  const { page } = app;
  const stored = (name: string) => readFileSync(join(app.project, ".devforge/run", name), "utf8");
  try {
    const chosen = page.getByRole("combobox", { name: "Run configuration" });
    const choose = async (name: string) => {
      await chosen.click(patient);
      await page.getByRole("option", { name, exact: true }).click();
    };
    await choose("Api");
    await choose("Edit Configurations…");
    const dialog = page.getByRole("dialog");
    await dialog.getByRole("combobox", { name: "Add a file of the project…" }).click();
    await page.getByRole("option", { name: ".env" }).click();
    await dialog.getByRole("combobox", { name: "Add a configuration…" }).click();
    assert.equal(await page.getByRole("option", { name: "Api", exact: true }).count(), 0, "it cannot run before itself");
    await page.getByRole("option", { name: "Make", exact: true }).last().click();
    await dialog.getByRole("button", { name: "Apply", exact: true }).click();
    await dialog.getByRole("group", { name: "Run first" }).getByText("Make").waitFor();

    await dialog.getByRole("button", { name: "Add configuration" }).click();
    await page.getByRole("menuitem", { name: "Group" }).click();
    await dialog.getByRole("textbox").first().fill("Both");
    await dialog.getByRole("checkbox", { name: "Web" }).click();
    await dialog.getByRole("checkbox", { name: "Api" }).click();
    await dialog.getByRole("button", { name: "Run", exact: true }).click();

    // What runs first is shown while it runs; the one that waits says so.
    await page.getByRole("tab", { name: "Api" }).click(patient);
    await page.getByText(/Waiting for .Make. to finish first…/).waitFor();
    await page.getByRole("tab", { name: "Make" }).click();
    await page.getByText("built first, from the file").first().waitFor(patient);
    assert.match(stored("Api.toml"), /before = \["Make"\]/);
    assert.match(stored("Api.toml"), /envFiles = \["\.env"\]/);
    assert.ok(existsSync(join(app.project, ".devforge/run/Both.toml")));

    // Stop ends all of the group.
    const stop = page.getByRole("button", { name: "Stop 'Both'" });
    await stop.click();
    await page.waitForFunction(() => document.querySelector<HTMLButtonElement>("[aria-label=\"Stop 'Both'\"]")?.disabled === true, undefined, patient);
  } finally {
    await app.close();
  }
});
