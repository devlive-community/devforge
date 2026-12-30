// Kotlin is run, tested and debugged from the marks beside its functions, built by Maven first.
import { test } from "node:test";

import type { Page } from "playwright-core";

import { choose, open, openFile } from "./app.ts";

const POM = `<project xmlns="http://maven.apache.org/POM/4.0.0">
  <modelVersion>4.0.0</modelVersion>
  <groupId>com.example</groupId>
  <artifactId>demo</artifactId>
  <version>1</version>
  <properties>
    <maven.compiler.source>17</maven.compiler.source>
    <maven.compiler.target>17</maven.compiler.target>
    <kotlin.compiler.jvmTarget>17</kotlin.compiler.jvmTarget>
    <project.build.sourceEncoding>UTF-8</project.build.sourceEncoding>
  </properties>
  <dependencies>
    <dependency>
      <groupId>org.jetbrains.kotlin</groupId> <!-- df-allow: forbidden-words where Maven has the compiler -->
      <artifactId>kotlin-stdlib</artifactId>
      <version>2.0.20</version>
    </dependency>
    <dependency>
      <groupId>org.junit.jupiter</groupId>
      <artifactId>junit-jupiter</artifactId>
      <version>5.10.2</version>
      <scope>test</scope>
    </dependency>
  </dependencies>
  <build>
    <sourceDirectory>src/main/kotlin</sourceDirectory>
    <testSourceDirectory>src/test/kotlin</testSourceDirectory>
    <plugins>
      <plugin>
        <groupId>org.jetbrains.kotlin</groupId> <!-- df-allow: forbidden-words where Maven has the compiler -->
        <artifactId>kotlin-maven-plugin</artifactId>
        <version>2.0.20</version>
        <executions>
          <execution><id>compile</id><goals><goal>compile</goal></goals></execution>
          <execution><id>test-compile</id><goals><goal>test-compile</goal></goals></execution>
        </executions>
      </plugin>
    </plugins>
  </build>
</project>
`;
// Not in the folders of its package, as Kotlin allows.
const APP = `package com.example.shop

fun main() {
    var sum = 0
    listOf(40, 2).forEach { price ->
        sum += price
    }
    println("answer $sum")
}
`;
const APP_TEST = `package com.example.shop

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Test

class SumTest {
    @Test
    fun \`adds two prices\`() {
        assertEquals(42, 40 + 2)
    }

    @Test
    fun differs() {
        assertEquals(5, 2 + 2)
    }
}
`;

/** Opens a file by its name, once a Java runtime to build with is chosen. */
async function show(page: Page, name: string) {
  await page.getByRole("button", { name: /^Use / }).click();
  await choose(page, "Navigate", "File…");
  const dialog = page.getByRole("dialog");
  await dialog.getByRole("textbox").fill(name);
  await dialog.getByText(name).first().waitFor();
  await page.keyboard.press("Enter");
}

const FILES = { "pom.xml": POM, "src/main/kotlin/App.kt": APP, "src/test/kotlin/AppTest.kt": APP_TEST };
// The Java language server is a large download, and nothing here needs it.
const WITHOUT = { without: ["java-jdt", "java-debug"] };
// Maven may download the compiler.
const patient = { timeout: 240_000 };

test("a Kotlin main function runs, and stops at a breakpoint in a lambda", async () => {
  const app = await open(FILES, WITHOUT);
  const { page } = app;
  try {
    await show(page, "App.kt");
    const mark = page.locator(".cm-df-runPlace").first();
    await mark.click(patient);
    await page.getByRole("menuitem", { name: /^Run “AppKt”$/ }).click();
    await page.getByText("answer 42").first().waitFor(patient);

    const line = await page.locator(".cm-line:visible", { hasText: "sum += price" }).boundingBox();
    const gutter = await page.locator(".cm-df-breakpoints:visible").boundingBox();
    if (!line || !gutter) throw new Error("the line has no place");
    await page.mouse.click(gutter.x + gutter.width / 2, line.y + line.height / 2);
    await page.locator(".cm-df-breakpoint").first().waitFor();
    await mark.click();
    await page.getByRole("menuitem", { name: /^Debug “AppKt”$/ }).click();
    const variables = page.getByRole("list", { name: "Variables", exact: true });
    await variables.getByText("price", { exact: true }).waitFor(patient);
    await variables.getByText("40", { exact: true }).first().waitFor();
    // Once for each price.
    await page.getByRole("button", { name: /^Resume/ }).first().click();
    await variables.getByText("2", { exact: true }).first().waitFor(patient);
    await page.getByRole("button", { name: /^Resume/ }).first().click();
    await page.getByRole("button", { name: "Run", exact: true }).last().click();
    await page.getByText("answer 42").first().waitFor(patient);
  } finally {
    await app.close();
  }
});

test("Kotlin tests run from the marks beside them", async () => {
  const app = await open(FILES, WITHOUT);
  const { page } = app;
  try {
    await show(page, "AppTest.kt");
    await page.locator(".cm-df-runPlace").first().click(patient);
    await page.getByRole("menuitem", { name: /^Run “SumTest”$/ }).click();
    await page.getByRole("treeitem", { name: /adds two prices/ }).first().waitFor(patient);
    await page.getByRole("treeitem", { name: /differs/ }).first().waitFor();
  } finally {
    await app.close();
  }
});

test("without a language server that is said, not that there is no declaration", async () => {
  const app = await open({ "App.kt": "fun greet() = 1\nfun main() { greet() }\n" }, { ...WITHOUT, bare: true });
  const { page } = app;
  try {
    await openFile(page, "App.kt");
    await page.getByText(/kotlin-lsp, the Kotlin language server, was not found/).waitFor();
    await page.locator(".cm-content").getByText("greet").first().click();
    await page.keyboard.press("F12");
    await page.getByText(/The language server of Kotlin is not there/).waitFor();
    if (process.env["CLICK_SHOTS"]) await page.screenshot({ path: `${process.env["CLICK_SHOTS"]}/kotlin-absent.png` });
    await page.getByRole("button", { name: "Open Settings", exact: true }).last().click();
    await page.getByRole("dialog").getByText("Language server", { exact: true }).waitFor();
  } finally {
    await app.close();
  }
});
