// A Java program is run from the mark beside its main method, built first by its build tool.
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
const HELLO = `package com.example;

public class Hello {
    public static void main(String[] args) {
        System.out.println("answer " + (40 + 2));
    }
}
`;

test("a main method runs from the mark beside it", async () => {
  // The language server is a large download, and nothing here needs it.
  const app = await open({ "pom.xml": POM, "src/main/java/com/example/Hello.java": HELLO }, { without: ["java-jdt", "java-debug"] });
  const { page } = app;
  // Maven may download what it builds with.
  const patient = { timeout: 120_000 };
  try {
    await page.getByRole("button", { name: /^Use / }).click();
    await choose(page, "Navigate", "File…");
    const dialog = page.getByRole("dialog");
    await dialog.getByRole("textbox").fill("Hello.java");
    await dialog.getByText("Hello.java").first().waitFor();
    await page.keyboard.press("Enter");
    // The class's own mark comes first; both offer to run the program.
    await page.locator(".cm-df-runPlace").nth(1).click(patient);
    await page.getByRole("menuitem", { name: /^Run “[^”]+”$/ }).click();
    await page.getByText("answer 42").first().waitFor(patient);
  } finally {
    await app.close();
  }
});
