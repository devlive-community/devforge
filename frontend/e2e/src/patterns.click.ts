// Java code found by its structure and replaced, and code that is there twice.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

import { open } from "./app.ts";

const TWICE = `{
    int total = first + second;
    log(total, "sum of both");
    save(total, first, second);
    notifyAll(total, first, second);
  }`;

test("Java code is found by its structure, replaced and compared", async () => {
  const app = await open({
    "src/A.java": `class A {\n  boolean one = name.equals(other);\n  boolean two = !(a + b).equals(c);\n  void m() ${TWICE}\n}\n`,
    "src/B.java": `class B {\n  boolean one = x.equals(y);\n  int n() ${TWICE}\n}\n`,
  });
  const { page } = app;
  const patient = { timeout: 30_000 };
  try {
    await page.getByRole("button", { name: "Java Patterns" }).first().click();
    await page.getByRole("textbox", { name: "Pattern", exact: true }).click();
    await page.keyboard.type("$a$ equals");
    await page.getByRole("button", { name: "Search", exact: true }).click();
    await page.getByRole("alert").getByText("This is not a Java expression").waitFor(patient);
    await page.getByRole("textbox", { name: "Pattern", exact: true }).click();
    await page.keyboard.press("ControlOrMeta+a");
    // The field closes the parenthesis itself.
    await page.keyboard.type("$a$.equals($b$");
    await page.getByRole("textbox", { name: "Replace with (optional)" }).click();
    await page.keyboard.type("Objects.equals($a$, $b$");
    await page.getByRole("button", { name: "Search", exact: true }).click();
    await page.getByText("3 places in 2 Java files").waitFor(patient);
    await page.getByText("Objects.equals((a + b), c)").waitFor();

    // All but the one in B.
    await page.getByRole("checkbox", { name: "src/B.java" }).click();
    await page.getByRole("button", { name: "Replace 2" }).click();
    await page.getByText("Replaced 2 places").first().waitFor(patient);
    const read = (name: string) => readFileSync(join(app.project, "src", name), "utf8");
    assert.match(read("A.java"), /one = Objects\.equals\(name, other\);/);
    assert.match(read("B.java"), /one = x\.equals\(y\);/);

    await page.getByRole("tab", { name: "Duplicates" }).click();
    await page.getByRole("combobox", { name: "At least" }).click();
    await page.getByRole("option", { name: "30 words" }).click();
    await page.getByRole("button", { name: "Find", exact: true }).click();
    await page.getByText("2 places, 4 lines").click(patient);
    await page.getByText("src/A.java:5").waitFor();
    await page.getByRole("button", { name: "Compare" }).click();
    await page.getByRole("dialog").getByText("src/B.java:4").waitFor(patient);
  } finally {
    await app.close();
  }
});
