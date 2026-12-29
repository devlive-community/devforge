// A Java program is run from the mark beside its main method, built first by its build tool.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { join } from "node:path";
import { test } from "node:test";

import type { Page } from "playwright-core";

import { choose, open } from "./app.ts";
import { model, settings } from "./model.ts";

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
      <groupId>org.junit.jupiter</groupId>
      <artifactId>junit-jupiter</artifactId>
      <version>5.10.2</version>
      <scope>test</scope>
    </dependency>
  </dependencies>
</project>
`;
const HELLO = `package com.example;

public class Hello {
    public static void main(String[] args) {
        System.out.println("answer " + (40 + 2));
    }
}
`;

/** Opens a class by its name, once a Java runtime to build with is chosen. */
async function show(page: Page, name: string) {
  await page.getByRole("button", { name: /^Use / }).click();
  await choose(page, "Navigate", "File…");
  const dialog = page.getByRole("dialog");
  await dialog.getByRole("textbox").fill(name);
  await dialog.getByText(name).first().waitFor();
  await page.keyboard.press("Enter");
}

test("a main method runs from the mark beside it", async () => {
  // The language server is a large download, and nothing here needs it.
  const app = await open({ "pom.xml": POM, "src/main/java/com/example/Hello.java": HELLO }, { without: ["java-jdt", "java-debug"] });
  const { page } = app;
  // Maven may download what it builds with.
  const patient = { timeout: 120_000 };
  try {
    await show(page, "Hello.java");
    // The class's own mark comes first; both offer to run the program.
    await page.locator(".cm-df-runPlace").nth(1).click(patient);
    await page.getByRole("menuitem", { name: /^Run “[^”]+”$/ }).click();
    await page.getByText("answer 42").first().waitFor(patient);
  } finally {
    await app.close();
  }
});

const SUM_TEST = `package com.example;

import static org.junit.jupiter.api.Assertions.assertEquals;

import org.junit.jupiter.api.Test;

class SumTest {
    @Test
    void adds() {
        assertEquals(4, 2 + 2);
    }

    @Test
    void differs() {
        assertEquals(5, 2 + 2);
    }
}
`;

test("a class's tests run, and the failed one says why", async () => {
  const app = await open({ "pom.xml": POM, "src/test/java/com/example/SumTest.java": SUM_TEST }, { without: ["java-jdt", "java-debug"] });
  const { page } = app;
  const patient = { timeout: 180_000 };
  try {
    await show(page, "SumTest.java");
    await page.locator(".cm-df-runPlace").first().click(patient);
    await page.getByRole("menuitem", { name: /^Run “[^”]+”$/ }).click();
    await page.getByText("1 passed, 1 failed, 0 skipped of 2").waitFor(patient);
    const tests = page.getByRole("tree", { name: "Tests" });
    await tests.getByRole("treeitem", { name: /differs/ }).click();
    await page.getByText("Expected", { exact: true }).waitFor();
    await page.getByRole("button", { name: "Run failed tests again" }).click();
    await page.getByText("0 passed, 1 failed, 0 skipped of 1").waitFor(patient);
  } finally {
    await app.close();
  }
});

test("the tests of a folder run from the project view", async () => {
  const app = await open({ "pom.xml": POM, "src/test/java/com/example/SumTest.java": SUM_TEST }, { without: ["java-jdt", "java-debug"] });
  const { page } = app;
  const patient = { timeout: 180_000 };
  try {
    await page.getByRole("button", { name: /^Use / }).click();
    const folder = page.getByRole("tree").first().getByText("src", { exact: true });
    const run = page.getByRole("menuitem", { name: "Run “src”" });
    // Known once the project was read.
    for (let tries = 0; tries < 60 && !(await run.isVisible()); tries++) {
      await page.keyboard.press("Escape");
      await folder.click({ button: "right" });
      await page.getByRole("menuitem", { name: "Rename…" }).waitFor();
      if (!(await run.isVisible())) await page.waitForTimeout(1000);
    }
    await run.click();
    await page.getByText("1 passed, 1 failed, 0 skipped of 2").waitFor(patient);
  } finally {
    await app.close();
  }
});

const LOOP = `package com.example;

public class Loop {
    public static void main(String[] args) {
        int total = 40;
        total += 2;
        System.out.println("total " + total);
    }
}
`;

// The language server is about 50 MB: only where it is wanted, or there already.
const debugs = process.env.CLICK_RESOURCES || process.env.CLICK_DOWNLOADS;

test("a program stops at a breakpoint, steps and goes on", { skip: debugs ? false : "needs the Java language server: set CLICK_RESOURCES or CLICK_DOWNLOADS" }, async () => {
  const app = await open({ "pom.xml": POM, "src/main/java/com/example/Loop.java": LOOP });
  const { page } = app;
  const patient = { timeout: 300_000 };
  try {
    await show(page, "Loop.java");
    const line = await page.locator(".cm-line:visible", { hasText: "total += 2;" }).boundingBox();
    const gutter = await page.locator(".cm-df-breakpoints:visible").boundingBox();
    if (!line || !gutter) throw new Error("the line has no place");
    await page.mouse.click(gutter.x + gutter.width / 2, line.y + line.height / 2);
    await page.locator(".cm-df-breakpoint").first().waitFor();
    await page.locator(".cm-df-runPlace").nth(1).click(patient);
    await page.getByRole("menuitem", { name: /^Debug “[^”]+”$/ }).click();
    const variables = page.getByRole("list", { name: "Variables", exact: true });
    await variables.getByText("40", { exact: true }).waitFor(patient);
    await page.getByRole("button", { name: "Step Over" }).first().click();
    await variables.getByText("42", { exact: true }).waitFor(patient);
    await page.getByRole("button", { name: /^Resume/ }).first().click();
    // The program writes to the Run window, not the Debug one shown now.
    await page.getByRole("button", { name: "Run", exact: true }).last().click();
    await page.getByText("total 42").first().waitFor(patient);
  } finally {
    await app.close();
  }
});

const COUNTER = `package com.example;

public class Counter {
    private int total = 40;

    void add(int more) {
        total += more;
    }

    public static void main(String[] args) {
        Counter counter = new Counter();
        System.out.println("ready");
        counter.add(2);
        counter.add(3);
        System.out.println("total " + counter.total);
    }
}
`;

test("a program stops where a method begins, and when a field changes", { skip: debugs ? false : "needs the Java language server: set CLICK_RESOURCES or CLICK_DOWNLOADS" }, async () => {
  const app = await open({ "pom.xml": POM, "src/main/java/com/example/Counter.java": COUNTER });
  const { page } = app;
  const patient = { timeout: 300_000 };
  try {
    await show(page, "Counter.java");
    const line = await page.locator(".cm-line:visible", { hasText: "void add(int more)" }).boundingBox();
    const gutter = await page.locator(".cm-df-breakpoints:visible").boundingBox();
    if (!line || !gutter) throw new Error("the line has no place");
    await page.mouse.click(gutter.x + gutter.width / 2, line.y + line.height / 2);
    await page.locator(".cm-df-breakpoint").first().waitFor();
    await page.locator(".cm-df-runPlace").first().click(patient);
    await page.getByRole("menuitem", { name: /^Debug “[^”]+”$/ }).click();
    const variables = page.getByRole("list", { name: "Variables", exact: true });
    await variables.getByRole("button", { name: /^more = 2/ }).waitFor(patient);
    await variables.getByRole("button", { name: /^this/ }).click();
    const field = variables.getByRole("listitem").filter({ hasText: /^total=40/ });
    await field.hover();
    await field.getByRole("button", { name: "Stop when total changes" }).click();
    await page.getByRole("tab", { name: "Breakpoints" }).click();
    const watched = page.getByRole("list", { name: "Watched fields" }).getByRole("listitem");
    await watched.filter({ hasText: "Counter.total" }).waitFor();
    // Without the breakpoint only the field stops it.
    await page.getByRole("button", { name: /^Remove the breakpoint at/ }).click();
    await page.getByRole("button", { name: /^Resume/ }).first().click();
    await page.getByRole("tab", { name: "Frames and Variables" }).click();
    await variables.getByRole("button", { name: /^more = 2/ }).waitFor(patient);
    await page.getByRole("button", { name: /^Resume/ }).first().click();
    await variables.getByRole("button", { name: /^more = 3/ }).waitFor(patient);
    await page.getByRole("tab", { name: "Breakpoints" }).click();
    await watched.getByRole("button", { name: /no more$/ }).click();
    await watched.waitFor({ state: "detached" });
    await page.getByRole("button", { name: /^Resume/ }).first().click();
    await page.getByRole("button", { name: "Run", exact: true }).last().click();
    await page.getByText("total 45").first().waitFor(patient);
  } finally {
    await app.close();
  }
});

const STUCK = `package com.example;

public class Stuck {
    static final Object A = new Object();
    static final Object B = new Object();

    static void take(Object first, Object second) {
        synchronized (first) {
            try {
                Thread.sleep(500);
            } catch (InterruptedException e) {
                return;
            }
            synchronized (second) {
                System.out.println("never");
            }
        }
    }

    public static void main(String[] args) throws Exception {
        new Thread(() -> take(A, B), "left").start();
        new Thread(() -> take(B, A), "right").start();
        Thread.sleep(1500);
        System.out.println("stuck now");
    }
}
`;

test("the threads of a program that hangs are shown, and a pasted stack trace leads to the code", async () => {
  const app = await open({ "pom.xml": POM, "src/main/java/com/example/Stuck.java": STUCK });
  const { page } = app;
  const patient = { timeout: 180_000 };
  try {
    await show(page, "Stuck.java");
    await page.locator(".cm-df-runPlace").first().click(patient);
    await page.getByRole("menuitem", { name: /^Run “[^”]+”$/ }).click();
    await page.locator("pre").getByText("stuck now").waitFor(patient);
    await page.getByRole("button", { name: "Show what the threads do" }).click();
    await page.getByRole("tab", { name: "Threads of Stuck" }).waitFor(patient);
    await page.getByText("Deadlock: these threads wait for each other").waitFor();
    await page.getByText("Found one Java-level deadlock").waitFor();
    await page.getByRole("link", { name: /Stuck\.java:15/ }).first().waitFor();
    await page.getByRole("tab", { name: "Threads of Stuck" }).getByRole("button", { name: "Close" }).click();
    await page.getByRole("button", { name: "Stop", exact: true }).last().click();

    await choose(page, "Run", "Show Pasted Output…");
    await page.getByRole("textbox", { name: "Output" }).fill("java.lang.IllegalStateException: from a server\n\tat com.example.Stuck.take(Stuck.java:14)\n\tat java.base/java.lang.Thread.run(Thread.java:840)\n");
    await page.getByRole("button", { name: "Show", exact: true }).click();
    await page.getByRole("tab", { name: "Pasted Output" }).waitFor();
    await page.getByRole("link").filter({ hasText: "Stuck.java:14" }).click();
    await page.locator(".cm-activeLine", { hasText: "synchronized (second)" }).waitFor();
  } finally {
    await app.close();
  }
});

test("the agent makes quick fixes, extracts code and formats a class", async () => {
  const path = "src/main/java/com/example/Order.java";
  const before = `package com.example;

import java.util.Map;
import java.util.Set;

public class Order {
    int total(int price, int count) {
          int sum = price * count + 5;
        return sum;
    }
}
`;
  const calls = [
    { name: "fix_problem", arguments: { path, line: 3 } },
    { name: "fix_problem", arguments: { path, line: 3, fix: "removeUnusedImports" } },
    { name: "extract_code", arguments: { path, code: "price * count", into: "method", name: "net" } },
    { name: "format_file", arguments: { path } },
  ];
  const results: string[] = [];
  const { server, url } = await model(({ messages }) => {
    const answers = messages.filter((message) => message.role === "tool");
    results.splice(0, results.length, ...answers.map((message) => JSON.stringify(message.content)));
    const call = calls[answers.length];
    if (!call) return { delta: { role: "assistant", content: "Tidied up." }, finish: "stop" };
    const said = { name: call.name, arguments: JSON.stringify(call.arguments) };
    return { delta: { role: "assistant", tool_calls: [{ index: 0, id: `c${answers.length}`, type: "function", function: said }] }, finish: "tool_calls" };
  });
  const app = await open({ "pom.xml": POM, [path]: before }, { without: ["java-jdt", "java-debug"], settings: settings(url) });
  const { page } = app;
  const patient = { timeout: 120_000 };
  try {
    await show(page, "Order.java");
    // The project is known once the language tells the imports nothing uses.
    await page.locator(".cm-lintRange-warning").first().waitFor(patient);
    await page.getByRole("button", { name: "AI Agent", exact: true }).click();
    const window = page.getByRole("region", { name: "AI Agent", exact: true });
    await window.getByRole("textbox", { name: "Task" }).fill("Tidy up the order");
    await window.getByRole("textbox", { name: "Task" }).press("Enter");
    for (let i = 0; i < calls.length; i++) {
      await window.getByRole("button", { name: "Approve", exact: true }).click(patient);
      for (const end = Date.now() + 60_000; results.length <= i; await page.waitForTimeout(100)) assert.ok(Date.now() < end, `call ${i} got no answer`);
    }
    await window.getByText("Tidied up.").waitFor(patient);
    assert.match(results[0] ?? "", /removeUnusedImports: /);
    assert.equal(
      await readFile(join(app.project, path), "utf8"),
      `package com.example;

public class Order {
    int total(int price, int count) {
        int sum = net(price, count) + 5;
        return sum;
    }

    private int net(int price, int count) {
        return price * count;
    }
}
`,
      results.join("\n"),
    );
  } finally {
    await app.close();
    server.close();
  }
});
