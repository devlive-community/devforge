// Files and folders are renamed and moved in the project view with the code that names them.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

import type { Page } from "playwright-core";

import { open } from "./app.ts";

const MAIN = "src/main/java/com/shop";
const TEST = "src/test/java/com/shop";
const FILES = {
  "pom.xml": `<project xmlns="http://maven.apache.org/POM/4.0.0">
  <modelVersion>4.0.0</modelVersion>
  <groupId>com.shop.service</groupId>
  <artifactId>shop</artifactId>
  <version>1</version>
</project>
`,
  [`${MAIN}/App.java`]: `package com.shop;

import com.shop.service.OrderService;

public class App {
    public static void main(String[] args) throws Exception {
        System.out.println(new OrderService().name());
        Class.forName("com.shop.service.OrderService");
    }
}
`,
  [`${MAIN}/service/OrderService.java`]: `package com.shop.service;

import com.shop.service.impl.Prices;

public class OrderService {
    // An OrderService knows its prices.
    public String name() { return "orders " + Prices.all(); }
}
`,
  [`${MAIN}/service/impl/Prices.java`]: `package com.shop.service.impl;

public class Prices {
    public static int all() { return 42; }
}
`,
  [`${MAIN}/service/notes.txt`]: "goes along\n",
  [`${TEST}/service/OrderServiceCheck.java`]: `package com.shop.service;

class OrderServiceCheck {
    OrderService service = new OrderService();
}
`,
  "src/main/resources/beans.xml": `<beans><bean id="orders" class="com.shop.service.OrderService"/></beans>\n`,
  "src/main/resources/application.yml": "logging.level:\n  com.shop.service: debug\n  com.shop.services: info\n",
  "README.md": "Start with com.shop.service.OrderService.\n",
};
const patient = { timeout: 60_000 };
const java = (() => {
  try {
    execFileSync("javac", ["-version"], { stdio: "ignore" });
    return false;
  } catch {
    return "no Java compiler is installed";
  }
})();

const shots = process.env.CLICK_SHOTS;
const shot = async (page: Page, name: string) => {
  if (shots) await page.screenshot({ path: join(shots, `${name}.png`) });
};
const row = (page: Page, name: string | RegExp) => page.getByRole("tree").first().getByText(name, { exact: true });

/** Asks to rename what is called `name` in the project view. */
async function rename(page: Page, name: string, to: string) {
  await row(page, name).click({ button: "right" });
  await page.getByRole("menuitem", { name: "Rename…" }).click();
  const dialog = page.getByRole("dialog", { name: `Rename ${name}` });
  await dialog.getByRole("textbox", { name: "Name" }).fill(to);
  return dialog;
}

/** Builds the Java files of `project` and runs its main class. */
async function run(project: string, sources: string[], main: string): Promise<string> {
  const out = await mkdtemp(join(tmpdir(), "classes-"));
  try {
    execFileSync("javac", ["-d", out, ...sources.map((file) => join(project, file))], { stdio: "pipe" });
    return execFileSync("java", ["-cp", out, main], { encoding: "utf8" }).trim();
  } finally {
    await rm(out, { recursive: true, force: true });
  }
}

test("a package renamed in the project view still builds, and comes back", { skip: java }, async () => {
  const app = await open(FILES, { without: ["java-jdt", "java-debug"] });
  const { page, project } = app;
  const read = (path: string) => readFile(join(project, path), "utf8");
  try {
    for (const folder of ["src", "main", "java", "com.shop"]) await row(page, folder).first().dblclick();
    const dialog = await rename(page, "service", "core");
    await shot(page, "rename-dialog");
    await dialog.getByRole("button", { name: "Rename", exact: true }).click();
    await page.getByText(/^Refactored \d+ files$/).waitFor(patient);

    assert.equal(existsSync(join(project, MAIN, "service")), false);
    assert.equal(existsSync(join(project, TEST, "service")), false);
    assert.equal(await read(`${MAIN}/core/notes.txt`), "goes along\n");
    assert.match(await read(`${MAIN}/core/impl/Prices.java`), /^package com\.shop\.core\.impl;/);
    assert.match(await read(`${MAIN}/App.java`), /forName\("com\.shop\.core\.OrderService"\)/);
    assert.match(await read("src/main/resources/beans.xml"), /class="com\.shop\.core\.OrderService"/);
    assert.equal(await read("src/main/resources/application.yml"), "logging.level:\n  com.shop.core: debug\n  com.shop.services: info\n");
    assert.equal(await read("pom.xml"), FILES["pom.xml"]);
    assert.equal(await read("README.md"), FILES["README.md"]);
    const files = [`${MAIN}/App.java`, `${MAIN}/core/OrderService.java`, `${MAIN}/core/impl/Prices.java`, `${TEST}/core/OrderServiceCheck.java`];
    assert.equal(await run(project, files, "com.shop.App"), "orders 42");

    await page.getByRole("button", { name: "Undo", exact: true }).last().click();
    await page.getByText(/^Took the changes back/).waitFor(patient);
    for (const [path, text] of Object.entries(FILES)) assert.equal(await read(path), text, path);
  } finally {
    await app.close();
  }
});

test("a class renamed in the project view is looked over first when asked", { skip: java }, async () => {
  const app = await open(FILES, { without: ["java-jdt", "java-debug"] });
  const { page, project } = app;
  const read = (path: string) => readFile(join(project, path), "utf8");
  try {
    for (const folder of ["src", "main", "java", "com.shop", "service"]) await row(page, folder).first().dblclick();
    const dialog = await rename(page, "OrderService.java", "Orders.java");
    await dialog.getByRole("checkbox", { name: "Also in comments, strings and documents" }).click();
    await dialog.getByRole("button", { name: "Preview", exact: true }).click();
    const preview = page.getByRole("dialog").filter({ has: page.getByRole("tree", { name: "Changes" }) });
    await preview.getByText("beans.xml").waitFor(patient);
    await preview.getByText("README.md").waitFor();
    await shot(page, "rename-preview");
    assert.match(await read("src/main/resources/beans.xml"), /OrderService/, "nothing is done yet");
    await preview.getByRole("button", { name: "Refactor", exact: true }).click();
    await page.getByText(/^Refactored \d+ files$/).waitFor(patient);
    assert.match(await read("src/main/resources/beans.xml"), /class="com\.shop\.service\.Orders"/);
    assert.equal(await read("README.md"), "Start with com.shop.service.Orders.\n");
    assert.match(await read(`${MAIN}/service/Orders.java`), /An Orders knows its prices/);
    const files = [`${MAIN}/App.java`, `${MAIN}/service/Orders.java`, `${MAIN}/service/impl/Prices.java`, `${TEST}/service/OrderServiceCheck.java`];
    assert.equal(await run(project, files, "com.shop.App"), "orders 42");
  } finally {
    await app.close();
  }
});
