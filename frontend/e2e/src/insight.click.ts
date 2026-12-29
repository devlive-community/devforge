// The Project Analysis window: lines by folder, licences exported, and a circle of packages.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

import { open } from "./app.ts";

test("lines are counted, licences listed and a circle of packages is found", async () => {
  const app = await open({
    "src/main/java/p/a/A.java": "package p.a;\n\nimport p.b.B;\n\n// note\npublic class A {}\n",
    "src/main/java/p/b/B.java": "package p.b;\n\nimport p.a.A;\n\npublic class B {}\n",
    "web/package.json": '{ "name": "web" }\n',
    "web/node_modules/left/package.json": '{ "name": "left", "version": "1.2.3", "license": "MIT" }\n',
    "web/node_modules/right/package.json": '{ "name": "right", "version": "2.0.0" }\n',
  });
  const { page } = app;
  const patient = { timeout: 30_000 };
  const shot = async (name: string) => {
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: `${process.env.CLICK_SHOTS}/${name}.png` });
  };
  try {
    await page.getByRole("button", { name: "Project Analysis" }).first().click();
    await page.getByRole("row", { name: "Java 2 6 1 4" }).waitFor(patient);
    await shot("insight-lines");
    await page.getByRole("table", { name: "Folder" }).getByRole("button", { name: "web" }).click();
    await page.getByRole("row", { name: "Total 1 1 0 0" }).waitFor();
    await page.getByRole("button", { name: "Up", exact: true }).click();
    await page.getByRole("table", { name: "Folder" }).getByRole("button", { name: "src" }).waitFor();

    await page.getByRole("tab", { name: "Licenses" }).click();
    const licences = page.getByRole("tree", { name: "Licenses" });
    await licences.getByRole("treeitem", { name: "Not stated 1" }).waitFor(patient);
    await licences.getByRole("treeitem", { name: "MIT 1" }).click();
    await licences.getByRole("treeitem", { name: "left 1.2.3" }).waitFor();
    await shot("insight-licences");
    await page.getByRole("button", { name: "Export…" }).click();
    await page.getByText("The list was saved").waitFor(patient);
    const saved = readFileSync(join(app.project, "../home/licenses.csv"), "utf8");
    assert.equal(saved, "Kind,Name,Version,License\nnpm,left,1.2.3,MIT\nnpm,right,2.0.0,\n");

    await page.getByRole("tab", { name: "Packages" }).click();
    const packages = page.getByRole("tree", { name: "Packages" });
    await page.getByText("1 group of packages depends on itself in a circle").waitFor(patient);
    await packages.getByRole("treeitem", { name: "Circle of 2: p.a, p.b" }).click();
    await packages.getByRole("treeitem", { name: "p.b → p.a 1" }).click();
    const place = packages.getByRole("treeitem", { name: "B.java p.a.A : 3" });
    await place.waitFor(patient);
    await shot("insight-packages");
    await place.dblclick();
    await page.getByRole("tab", { name: "B.java" }).waitFor();
    await page.locator(".cm-activeLine", { hasText: "import p.a.A;" }).waitFor();
  } finally {
    await app.close();
  }
});
