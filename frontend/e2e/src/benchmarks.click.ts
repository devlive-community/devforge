// A JMH benchmark runs from the mark beside it, and the second run is compared with the first.
import { test } from "node:test";

import { choose, open, toolWindow } from "./app.ts";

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
  <dependencies>
    <dependency>
      <groupId>org.openjdk.jmh</groupId>
      <artifactId>jmh-core</artifactId>
      <version>1.37</version>
    </dependency>
  </dependencies>
  <build>
    <plugins>
      <plugin>
        <artifactId>maven-compiler-plugin</artifactId>
        <configuration>
          <annotationProcessorPaths>
            <path>
              <groupId>org.openjdk.jmh</groupId>
              <artifactId>jmh-generator-annprocess</artifactId>
              <version>1.37</version>
            </path>
          </annotationProcessorPaths>
        </configuration>
      </plugin>
    </plugins>
  </build>
</project>
`;
const SUMS = `package com.example;

import java.util.concurrent.TimeUnit;
import org.openjdk.jmh.annotations.*;

@State(Scope.Benchmark)
@BenchmarkMode(Mode.AverageTime)
@OutputTimeUnit(TimeUnit.NANOSECONDS)
@Fork(1)
@Warmup(iterations = 1, time = 100, timeUnit = TimeUnit.MILLISECONDS)
@Measurement(iterations = 3, time = 100, timeUnit = TimeUnit.MILLISECONDS)
public class Sums {
    int size = 100;

    @Benchmark
    public int loop() {
        int sum = 0;
        for (int i = 0; i < size; i++) sum += i * i;
        return sum;
    }
}
`;

test("a benchmark runs from its mark and is compared with the time before", async () => {
  const app = await open({ "pom.xml": POM, "src/main/java/com/example/Sums.java": SUMS }, { without: ["java-jdt", "java-debug"] });
  const { page } = app;
  // Maven may download what it builds with.
  const patient = { timeout: 180_000 };
  try {
    await page.getByRole("button", { name: /^Use / }).click();
    await choose(page, "Navigate", "File…");
    const dialog = page.getByRole("dialog");
    await dialog.getByRole("textbox").fill("Sums.java");
    await dialog.getByText("Sums.java").first().waitFor();
    await page.keyboard.press("Enter");
    // The class has a mark, then the method.
    await page.locator(".cm-df-runPlace").nth(1).click(patient);
    await page.getByRole("menuitem", { name: /^Run “[^”]+”$/ }).click();
    await page.getByText("# Run complete").first().waitFor(patient);
    await toolWindow(page, "Benchmarks");
    const results = page.getByRole("table", { name: "Benchmarks" });
    await results.getByText("Not measured before").waitFor(patient);

    await page.locator(".cm-df-runPlace").nth(1).click();
    await page.getByRole("menuitem", { name: /^Run “[^”]+”$/ }).click();
    // The output comes in front once it runs.
    await page.getByText("# Run complete").first().waitFor(patient);
    await toolWindow(page, "Benchmarks");
    await results.getByText(/(within the error|better|worse)$/).waitFor(patient);
    // The name leads to its source.
    await results.getByRole("button", { name: "Sums.loop" }).click();
    await page.locator(".cm-activeLine").getByText("public int loop()").waitFor();
  } finally {
    await app.close();
  }
});
