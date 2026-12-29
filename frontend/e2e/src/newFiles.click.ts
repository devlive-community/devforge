// New files from the project view: what plugins offer, files with a fixed name, and the user's own.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

import type { Page } from "playwright-core";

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
    await item(page, "Vue Component…").waitFor();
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
