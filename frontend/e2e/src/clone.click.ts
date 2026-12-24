// A project made by cloning a repository, from the welcome window.
import assert from "node:assert/strict";
import { existsSync, mkdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { test } from "node:test";

import { open } from "./app.ts";

test("a repository is cloned under the name its address gives", async () => {
  const app = await open({ "a.txt": "one\n" }, { git: true });
  const { page, project } = app;
  const folder = join(dirname(project), "clones");
  mkdirSync(folder);
  try {
    // The host shows projects only: the page is told that this window is the welcome window.
    await page.route("**/*", async (route) => {
      if (route.request().resourceType() !== "document") return route.continue();
      const answer = await route.fetch();
      const body = (await answer.text()).replace(/"view":\{"kind":"project",.*?\}\}/, '"view":{"kind":"welcome"}');
      assert.match(body, /"kind":"welcome"/);
      await route.fulfill({ response: answer, body });
    });
    await page.reload();
    // The first start of all.
    await page.getByRole("button", { name: "Skip" }).click();
    await page.getByRole("button", { name: "New Project…" }).click();

    const dialog = page.getByRole("dialog");
    await dialog.getByRole("option", { name: "Git Repository" }).click();
    const name = dialog.getByRole("textbox", { name: "Name" });
    const address = dialog.getByRole("group", { name: "Address" }).getByRole("textbox");
    await dialog.getByRole("textbox", { name: "Location" }).fill(folder);
    await address.fill(join(dirname(project), "missing.git"));
    assert.equal(await name.inputValue(), "missing");
    await dialog.getByRole("button", { name: "Create" }).click();
    await dialog.getByText(/git clone failed/).waitFor();
    assert.equal(existsSync(join(folder, "missing")), false, "nothing is left of a failed one");

    await address.fill(project);
    assert.equal(await name.inputValue(), "demo");
    await dialog.getByRole("button", { name: "Create" }).click();
    await dialog.waitFor({ state: "detached" });
    assert.ok(existsSync(join(folder, "demo", "a.txt")));
  } finally {
    await app.close();
  }
});
