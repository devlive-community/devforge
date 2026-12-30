// New files from the project view: what plugins offer, files with a fixed name, and the user's own.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

import type { Locator, Page } from "playwright-core";

import { choose, open } from "./app.ts";

const FILES = { "src/keep.txt": "x\n", "a.txt": "a\n" };
const shots = process.env.CLICK_SHOTS;
const title = (page: Page, name: string) => page.getByRole("region", { name: "Project" }).getByRole("button", { name, exact: true });
const item = (page: Page, name: string) => page.getByRole("menuitem", { name, exact: true });
const row = (page: Page, name: string) => page.getByRole("tree").first().getByText(name, { exact: true });

/** Opens New on `folder` and shows what has `text` in it. */
async function search(page: Page, folder: string, text: string) {
  await row(page, folder).click();
  await title(page, "New…").click();
  await page.getByPlaceholder("Find a kind of file").fill(text);
}

test("plugins offer the files they are for", async () => {
  const app = await open(FILES, { without: ["java-jdt", "java-debug"] });
  const { page } = app;
  try {
    await row(page, "src").click();
    await title(page, "New…").click();
    await item(page, "GraphQL File…").waitFor();
    await item(page, "Java").waitFor();
    if (shots) {
      await page.waitForTimeout(400);
      await page.screenshot({ path: `${shots}/new-files.png` });
    }
    await page.keyboard.type("go test");
    await item(page, "Go Test…").click();
    const dialog = page.getByRole("dialog");
    await dialog.getByRole("textbox").fill("cart");
    await dialog.getByText("Creates cart_test.go").waitFor();
    await page.keyboard.press("Enter");
    await page.getByRole("tab", { name: /cart_test\.go/ }).waitFor();
    assert.match(readFileSync(join(app.project, "src/cart_test.go"), "utf8"), /^package src\n/);

    // One that always has the same name asks for none.
    await search(page, "src", "dockerfile");
    await item(page, "Dockerfile").click();
    await page.getByRole("tab", { name: /Dockerfile/ }).waitFor();
    assert.match(readFileSync(join(app.project, "src/Dockerfile"), "utf8"), /^FROM \n/);

    // Kinds of .gitignore add up in one file.
    await search(page, "src", "rust");
    await item(page, ".gitignore: Rust").click();
    await page.getByRole("tab", { name: /\.gitignore/ }).waitFor();
    await search(page, "src", "go");
    await item(page, ".gitignore: Go").click();
    await page.locator(".cm-content:visible").getByText("go.work.sum").waitFor();
    const ignored = readFileSync(join(app.project, "src/.gitignore"), "utf8");
    assert.match(ignored, /^# Rust\ntarget\/[\s\S]*\n\n# Go\nbin\/\n/);
  } finally {
    await app.close();
  }
});

test("the user's own kinds of files are offered at once", async () => {
  const app = await open(FILES, { without: ["java-jdt", "java-debug"] });
  const { page } = app;
  try {
    await row(page, "src").click({ button: "right" });
    await item(page, "New").hover();
    await item(page, "Edit File Templates…").click();
    const settings = page.getByRole("dialog");
    await settings.getByLabel("Name in the menu").fill("Page Object");
    await settings.getByLabel("File name, e.g. $NAME$.page.ts").fill("a/$NAME$.ts");
    await settings.getByText("The file name takes no folders, and $NAME$ once at most").waitFor();
    await settings.getByLabel("File name, e.g. $NAME$.page.ts").fill("$NAME$.page.ts");
    await settings.getByLabel("Text of the file").fill("export class $NAME$ {$END$}\n");
    await settings.getByRole("button", { name: "Save File Template" }).click();
    await settings.getByRole("option", { name: /Page Object/ }).waitFor();
    if (shots) await page.screenshot({ path: `${shots}/own-files.png` });
    await settings.getByRole("button", { name: "Close" }).click();
    await settings.waitFor({ state: "hidden" });

    await search(page, "src", "page obj");
    await item(page, "Page Object").click();
    await page.getByRole("dialog").getByRole("textbox").fill("Login");
    await page.keyboard.press("Enter");
    await page.getByRole("tab", { name: /Login\.page\.ts/ }).waitFor();
    assert.equal(readFileSync(join(app.project, "src/Login.page.ts"), "utf8"), "export class Login {}\n");
  } finally {
    await app.close();
  }
});

test("a plugin's templates are changed on its own page", async () => {
  const app = await open({ ...FILES, "src/.gitignore": "target/\n" }, { without: ["java-jdt", "java-debug"] });
  const { page } = app;
  const ignore = async () => {
    await row(page, "src").click({ button: "right" });
    await item(page, "New").hover();
    await item(page, ".gitignore").hover();
  };
  try {
    await page.setViewportSize({ width: 1400, height: 640 });
    await row(page, "src").click({ button: "right" });
    await item(page, "New").hover();
    // The menu is longer than the window: it says so, and what one changes oneself is in sight.
    await page.getByRole("menu").last().locator("[data-more]").waitFor();
    for (const name of [".gitignore", "Edit File Templates…"]) {
      const at = await item(page, name).boundingBox();
      assert.ok(at && at.y + at.height < page.viewportSize()!.height - 24, `${name} is below the window`);
    }
    if (shots) await page.screenshot({ path: `${shots}/new-long.png` });
    await item(page, ".gitignore").hover();
    await item(page, ".gitignore: Terraform").waitFor();
    if (shots) await page.screenshot({ path: `${shots}/new-ignore.png` });
    await item(page, "Edit Templates…").click();

    const settings = page.getByRole("dialog");
    // One that comes with the plugin is changed, one is taken away, and one is new.
    await settings.getByRole("option", { name: ".gitignore: Rust" }).click();
    const save = settings.getByRole("button", { name: "Save File Template" });
    assert.ok(await save.isDisabled(), "nothing is changed yet");
    await settings.getByLabel("Text of the file").fill("target/\nours/\n");
    await settings.getByRole("button", { name: "Save File Template" }).click();
    await settings.getByRole("option", { name: ".gitignore: PHP" }).click();
    await settings.getByRole("button", { name: "Remove kind of file" }).click();
    await settings.getByRole("option", { name: ".gitignore: PHP" }).waitFor({ state: "detached" });
    await settings.getByRole("button", { name: "New kind of file" }).click();
    await page.keyboard.type("Our rules");
    await settings.getByLabel("File name, e.g. $NAME$.page.ts").fill(".gitignore");
    await settings.getByLabel("Text of the file").fill("target/\nsecret/\n");
    await settings.getByRole("button", { name: "Save File Template" }).click();
    await settings.getByRole("option", { name: /Our rules/ }).waitFor();
    if (shots) await page.screenshot({ path: `${shots}/ignore-page.png` });
    await settings.getByRole("button", { name: "Close" }).click();
    await settings.waitFor({ state: "hidden" });

    await ignore();
    assert.equal(await item(page, ".gitignore: PHP").count(), 0);
    await item(page, "Our rules").click();
    await page.getByRole("tab", { name: /\.gitignore/ }).waitFor();
    const text = () => readFileSync(join(app.project, "src/.gitignore"), "utf8");
    await until(() => text() === "target/\n\nsecret/\n", text);
    await ignore();
    await item(page, ".gitignore: Rust").click();
    await until(() => text() === "target/\n\nsecret/\n\nours/\n", text);
  } finally {
    await app.close();
  }
});

test("every plugin's page has its templates, also of one without other settings", async () => {
  const app = await open(FILES, { without: ["java-jdt", "java-debug"] });
  const { page } = app;
  const settings = page.getByRole("dialog");
  const text = settings.getByLabel("Text of the file");
  const save = settings.getByRole("button", { name: "Save File Template" });
  const edit = async (plugin: string) => {
    await row(page, "src").click({ button: "right" });
    await item(page, "New").hover();
    await item(page, plugin).hover();
    await item(page, "Edit Templates…").click();
    await settings.getByText("Templates for new files").waitFor();
  };
  const close = async () => {
    await settings.getByRole("button", { name: "Close" }).click();
    await settings.waitFor({ state: "hidden" });
  };
  try {
    await edit("Dockerfile");
    if (shots) await page.screenshot({ path: `${shots}/templates-docker.png` });
    await settings.getByRole("option", { name: /^Dockerfile/ }).first().click();
    await text.fill("FROM ours\n");
    await save.click();
    await close();
    await search(page, "src", "dockerfile");
    await item(page, "Dockerfile").click();
    const made = () => readFileSync(join(app.project, "src/Dockerfile"), "utf8");
    await page.getByRole("tab", { name: /Dockerfile/ }).waitFor();
    assert.equal(made(), "FROM ours\n");

    // One with settings of its own has them there too; what is changed back is the plugin's again.
    await edit("Java");
    await settings.getByRole("option", { name: /Class/ }).first().click();
    if (shots) await page.screenshot({ path: `${shots}/templates-java.png` });
    const before = await text.inputValue();
    await text.fill("class Mine {}\n");
    await save.click();
    const reset = settings.getByRole("button", { name: "Reset to default" }).last();
    await enabled(reset, true);
    await text.fill(before);
    await save.click();
    await enabled(reset, false);
    await close();
  } finally {
    await app.close();
  }
});

async function until(done: () => boolean, seen: () => string) {
  for (const end = Date.now() + 10_000; !done(); await new Promise((next) => setTimeout(next, 50))) {
    assert.ok(Date.now() < end, seen());
  }
}

async function enabled(button: Locator, expected: boolean) {
  for (const end = Date.now() + 10_000; (await button.isEnabled()) !== expected; await new Promise((next) => setTimeout(next, 50))) {
    assert.ok(Date.now() < end, `the button is ${expected ? "still disabled" : "still enabled"}`);
  }
}
