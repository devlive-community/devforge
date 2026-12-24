// Newer versions of dependencies, asked of Maven Central, and leaving one out in the POM.
import assert from "node:assert/strict";
import { test } from "node:test";

import type { Page } from "playwright-core";

import { open } from "./app.ts";

const POM = `<project xmlns="http://maven.apache.org/POM/4.0.0">
  <modelVersion>4.0.0</modelVersion>
  <groupId>com.example</groupId>
  <artifactId>demo</artifactId>
  <version>1</version>
  <properties>
    <junit.version>5.10.2</junit.version>
  </properties>
  <dependencies>
    <dependency>
      <groupId>org.junit.jupiter</groupId>
      <artifactId>junit-jupiter</artifactId>
      <version>\${junit.version}</version>
    </dependency>
  </dependencies>
</project>
`;
const BUILD = `plugins { id("java") }

dependencies {
    implementation("commons-io:commons-io:2.11.0")
}
`;
const patient = { timeout: 180_000 };
const without = ["java-jdt", "java-debug"];

const line = (page: Page, text: string | RegExp) => page.locator(".cm-line:visible", { hasText: text });

test("a POM's property goes to the newest version", async () => {
  const app = await open({ "pom.xml": POM }, { without });
  const { page } = app;
  try {
    await page.getByRole("treeitem", { name: "pom.xml" }).dblclick();
    await line(page, "5.10.2").waitFor();
    await page.getByRole("button", { name: "Dependency Analyzer" }).click();
    await page.getByRole("combobox", { name: "Show", exact: true }).click(patient);
    await page.getByRole("option", { name: "Dependency updates" }).click();
    await page.getByRole("button", { name: "Check for Updates" }).click();
    await page.getByText("1 newer version").waitFor(patient);
    await page.getByRole("button", { name: "Update org.junit.jupiter:junit-jupiter" }).click();
    await page.getByText("Everything is up to date").waitFor(patient);
    assert.equal(await line(page, "5.10.2").count(), 0);
    assert.match((await line(page, "<junit.version>").textContent()) ?? "", /<junit\.version>\d+\.\d+\.\d+</);
  } finally {
    await app.close();
  }
});

test("a dependency another one brings is excluded", async () => {
  const app = await open({ "pom.xml": POM }, { without });
  const { page } = app;
  try {
    await page.getByRole("button", { name: /^Use / }).click();
    await page.getByRole("treeitem", { name: "pom.xml" }).dblclick();
    await page.getByRole("button", { name: "Dependency Analyzer" }).click();
    await page.getByRole("combobox", { name: "Show", exact: true }).click(patient);
    await page.getByRole("option", { name: "All dependencies" }).click();
    await page.getByRole("option", { name: /junit-jupiter-params/ }).click(patient);
    await page.getByRole("button", { name: "Exclude", exact: true }).first().click();
    await line(page, "<exclusion>").waitFor();
    await line(page, "<artifactId>junit-jupiter-params</artifactId>").waitFor();
  } finally {
    await app.close();
  }
});

test("a Gradle script's dependency goes to the newest version", async () => {
  const app = await open({ "settings.gradle.kts": "", "build.gradle.kts": BUILD }, { without });
  const { page } = app;
  try {
    await page.getByRole("treeitem", { name: "build.gradle.kts" }).dblclick();
    await line(page, "2.11.0").waitFor();
    await page.getByRole("button", { name: "Gradle", exact: true }).click();
    await page.getByRole("button", { name: "Dependency updates" }).click(patient);
    await page.getByRole("button", { name: "Check for Updates" }).click();
    await page.getByRole("button", { name: "Update commons-io:commons-io" }).click(patient);
    await page.getByText("Everything is up to date").waitFor(patient);
    // Not the date some early versions have for a number.
    assert.match((await line(page, "commons-io").textContent()) ?? "", /:2\.\d+\.\d+"/);
  } finally {
    await app.close();
  }
});
