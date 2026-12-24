// Inspecting the code of the whole project.
import assert from "node:assert/strict";
import { test } from "node:test";

import { choose, open } from "./app.ts";

test("inspecting the code lists the problems of files that are not open", async () => {
  const app = await open({
    "data.json": '{ "a": 1, "a": 2 }\n',
    "conf/page.xml": "<page>\n  <title>hi</page>\n",
    "node_modules/lib/broken.json": "{\n",
    "fine.json": "{}\n",
  });
  const { page } = app;
  const panel = page.getByRole("region", { name: "Problems", exact: true });
  const problems = panel.getByRole("option");
  try {
    await choose(page, "Run", "Inspect Code");
    await panel.getByRole("status").filter({ hasText: "files inspected" }).waitFor();
    const groups = await panel.getByRole("group").evaluateAll((all) => all.map((group) => group.getAttribute("aria-label")));
    assert.deepEqual(groups, ["conf/page.xml", "data.json"]);

    await panel.getByRole("group", { name: "conf/page.xml" }).getByRole("option").first().click();
    await page.getByRole("tab", { name: /page\.xml/ }).waitFor();

    const all = await problems.count();
    await panel.getByRole("textbox").fill("data.json");
    await panel.getByRole("group", { name: "conf/page.xml" }).waitFor({ state: "detached" });
    assert.ok((await problems.count()) < all);
    await page.keyboard.press("Enter");
    await page.getByRole("tab", { name: /data\.json/ }).waitFor();
  } finally {
    await app.close();
  }
});

test("Java files are inspected against their project without being opened", async () => {
  const source = "src/main/java/com/example";
  const app = await open({
    "pom.xml": '<project xmlns="http://maven.apache.org/POM/4.0.0"><modelVersion>4.0.0</modelVersion><groupId>com.example</groupId><artifactId>demo</artifactId><version>1</version></project>\n',
    [`${source}/Known.java`]: "package com.example;\n\npublic class Known {}\n",
    [`${source}/Main.java`]: "package com.example;\n\npublic class Main {\n    Known known;\n    Missing missing;\n}\n",
  });
  const { page } = app;
  const panel = page.getByRole("region", { name: "Problems", exact: true });
  try {
    await page.getByRole("button", { name: /^Use / }).click();
    await choose(page, "Run", "Inspect Code");
    const problem = panel.getByRole("group", { name: `${source}/Main.java` }).getByRole("option", { name: /Missing/ });
    await problem.waitFor({ timeout: 60_000 });
    await panel.getByRole("status").filter({ hasText: "files inspected" }).waitFor();
    assert.equal(await panel.getByRole("option", { name: /Known/ }).count(), 0);
    await problem.click();
    await page.locator(".cm-activeLine:visible", { hasText: "Missing missing" }).waitFor();
  } finally {
    await app.close();
  }
});
