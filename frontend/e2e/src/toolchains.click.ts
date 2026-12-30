// Which SDK a project uses is chosen for it, whatever its files ask for.
import assert from "node:assert/strict";
import { join } from "node:path";
import { test } from "node:test";

import { choose, open } from "./app.ts";

const POM = `<project xmlns="http://maven.apache.org/POM/4.0.0">
  <modelVersion>4.0.0</modelVersion>
  <groupId>com.example</groupId>
  <artifactId>demo</artifactId>
  <version>1</version>
  <properties>
    <maven.compiler.source>17</maven.compiler.source>
    <maven.compiler.target>17</maven.compiler.target>
    <project.build.sourceEncoding>UTF-8</project.build.sourceEncoding>
  </properties>
</project>
`;
const WHICH = `package com.example;

public class Which {
    public static void main(String[] args) {
        System.out.println("runs on " + System.getProperty("java.version"));
    }
}
`;

test("a program runs with the JDK chosen for its project", async (t) => {
  const app = await open({ "pom.xml": POM, "src/main/java/com/example/Which.java": WHICH }, { without: ["java-jdt", "java-debug"] });
  const { page } = app;
  const patient = { timeout: 120_000 };
  try {
    await choose(page, "File", "Settings…");
    const settings = page.getByRole("dialog", { name: "Settings" });
    await settings.getByRole("navigation").getByText("Toolchains", { exact: true }).click();
    await settings.getByRole("button", { name: "Detect", exact: true }).click();
    await settings.getByRole("tab", { name: /^JDK/ }).click(patient);
    const uses = settings.getByRole("combobox", { name: "This project uses" });
    await uses.waitFor(patient);
    await uses.click();
    const offered = await page.getByRole("option").allTextContents();
    assert.match(offered[0] ?? "", /^(What the project asks for \(.+\)|Found automatically)$/);
    // The oldest that can build it: not the one taken by itself where there is more than one.
    const fit = offered.slice(1).filter((label) => Number(/ (\d+)/.exec(label)?.[1]) >= 17);
    const chosen = fit[fit.length - 1];
    if (!chosen) {
      t.skip("no JDK 17 or later on this machine");
      return;
    }
    await page.getByRole("option", { name: chosen, exact: true }).click();
    await uses.getByText(chosen).waitFor();
    if (process.env["CLICK_SHOTS"]) await page.screenshot({ path: join(process.env["CLICK_SHOTS"], "toolchains.png") });
    await settings.getByRole("button", { name: "Close" }).click();

    await choose(page, "Navigate", "File…");
    await page.getByRole("dialog").getByRole("textbox").fill("Which.java");
    await page.getByRole("dialog").getByText("Which.java").first().waitFor();
    await page.keyboard.press("Enter");
    await page.locator(".cm-df-runPlace").nth(1).click(patient);
    await page.getByRole("menuitem", { name: /^Run “[^”]+”$/ }).click();
    const version = / (\d+(?:\.\d+)*)/.exec(chosen)?.[1] ?? "";
    await page.getByText(new RegExp(`runs on ${version.replaceAll(".", "\\.")}`)).first().waitFor(patient);
  } finally {
    await app.close();
  }
});
