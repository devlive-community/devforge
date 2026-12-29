// Settings › Languages: who answers each feature, a tab for each language.

import assert from "node:assert/strict";
import { test } from "node:test";

import { choose, open } from "./app.ts";

test("each language has a tab that names its providers", async () => {
  const app = await open({ "a.txt": "x\n" });
  const { page } = app;
  try {
    await choose(page, "File", "Settings…");
    const dialog = page.getByRole("dialog", { name: "Settings" });
    await dialog.getByRole("button", { name: "Languages", exact: true }).click();
    const tabs = dialog.getByRole("tablist", { name: "Who answers what" });
    await tabs.waitFor();
    const few = await tabs.getByRole("tab").count();
    await dialog.getByRole("switch", { name: "Also show languages with a single provider" }).click();
    const all = await tabs.getByRole("tab").count();
    assert.ok(all > few, `${few} of ${all}`);

    // One language at a time, with who provides it.
    await tabs.getByRole("tab", { name: "Java", exact: true }).click();
    const panel = dialog.getByRole("tabpanel").last();
    await panel.getByText(/^Provided by: .+, /).waitFor();
    const hover = panel.getByRole("combobox", { name: "Hover" });
    assert.equal(await hover.count(), 1);
    assert.match(await hover.innerText(), /^Automatic: \S/);
    // Every feature has a name of its own, not its id.
    assert.equal(await panel.getByText(/^[a-z]+[A-Z]/).count(), 0);
    await hover.click();
    await page.getByRole("option", { name: "Off", exact: true }).click();
    await tabs.getByRole("tab", { name: /^Java\b/ }).getByLabel("Changed from the default").waitFor();
    // Every tab is in sight: none has to be scrolled to sideways.
    const box = await tabs.evaluate((node) => ({ wide: node.scrollWidth, shown: node.clientWidth }));
    assert.ok(box.wide <= box.shown, JSON.stringify(box));
  } finally {
    await app.close();
  }
});
