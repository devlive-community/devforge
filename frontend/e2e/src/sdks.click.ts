// Every language's SDK is chosen for a project, from those really on this computer.
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

import type { Locator, Page } from "playwright-core";

import { choose, open } from "./app.ts";

const patient = { timeout: 90_000 };

/** The toolchains page. */
async function toolchains(page: Page): Promise<Locator> {
  await choose(page, "File", "Settings…");
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("navigation").getByText("Toolchains", { exact: true }).click();
  return settings;
}

/** Chooses for the project the last of `kind` that `fits`, and answers its label. */
async function chooseLast(page: Page, settings: Locator, kind: RegExp, fits: (label: string) => boolean): Promise<string | null> {
  await settings.getByRole("tab", { name: kind }).click(patient);
  // Only of the kind that is shown.
  await settings.getByRole("button", { name: "Detect", exact: true }).click(patient);
  await page.getByText(/: found \d+, \d+ new$/).waitFor(patient);
  const uses = settings.getByRole("combobox", { name: "This project uses" });
  if ((await settings.getByText(/^No .* yet\./).count()) > 0) return null;
  await uses.click();
  const offered = (await page.getByRole("option").allTextContents()).slice(1).filter(fits);
  const chosen = offered[offered.length - 1];
  if (!chosen) {
    await page.keyboard.press("Escape");
    return null;
  }
  await page.getByRole("option", { name: chosen, exact: true }).click();
  await uses.getByText(chosen).waitFor();
  return chosen;
}

/** The SDK the status bar shows. */
const current = (page: Page) => page.getByRole("contentinfo", { name: "Status bar" });

async function run(page: Page, file: string) {
  await choose(page, "Navigate", "File…");
  await page.getByRole("dialog").getByRole("textbox").fill(file);
  await page.getByRole("dialog").getByText(file).first().waitFor();
  await page.keyboard.press("Enter");
  await page.locator(".cm-df-runPlace").first().click(patient);
  await page.getByRole("menuitem", { name: /^Run “[^”]+”$/ }).click();
}

const numbers = (label: string) => /(\d+(?:\.\d+)+)/.exec(label)?.[1] ?? "";

test("a Python program runs with the interpreter chosen for its project", async (t) => {
  const which = 'import platform\n\nif __name__ == "__main__":\n    print("runs on", platform.python_version())\n';
  const app = await open({ "which.py": which });
  const { page } = app;
  try {
    const settings = await toolchains(page);
    if (process.env["CLICK_SHOTS"]) await page.screenshot({ path: join(process.env["CLICK_SHOTS"], "sdks.png") });
    // The oldest: not the one taken by itself where there is more than one.
    const chosen = await chooseLast(page, settings, /^Python/, (label) => /^3\.\d+\.\d+ /.test(label));
    if (!chosen) return t.skip("no Python on this machine");
    await settings.getByRole("button", { name: "Close" }).click();
    await run(page, "which.py");
    await page.getByText(`runs on ${numbers(chosen)}`).first().waitFor(patient);
  } finally {
    await app.close();
  }
});

test("a JavaScript program runs with the Node.js chosen for its project", async (t) => {
  const app = await open({ "package.json": '{ "name": "which", "version": "1.0.0", "scripts": { "which": "node which.js" } }', "which.js": 'console.log("runs on", process.version);\n' });
  const { page } = app;
  try {
    const settings = await toolchains(page);
    const chosen = await chooseLast(page, settings, /^Node\.js/, () => true);
    if (!chosen) return t.skip("no Node.js on this machine");
    await settings.getByRole("button", { name: "Close" }).click();
    await run(page, "package.json");
    await page.getByText(`runs on v${numbers(chosen)}`).first().waitFor(patient);
  } finally {
    await app.close();
  }
});

test("a Go program runs with the SDK chosen for its project", async (t) => {
  const main = 'package main\n\nimport (\n\t"fmt"\n\t"runtime"\n)\n\nfunc main() {\n\tfmt.Println("runs on", runtime.Version())\n}\n';
  const app = await open({ "go.mod": "module which\n\ngo 1.20\n", "main.go": main });
  const { page } = app;
  try {
    const settings = await toolchains(page);
    const chosen = await chooseLast(page, settings, /^Go(?!r)/, () => true);
    if (!chosen) return t.skip("no Go on this machine");
    await settings.getByRole("button", { name: "Close" }).click();
    await run(page, "main.go");
    await page.getByText(`runs on go${numbers(chosen)}`).first().waitFor(patient);
  } finally {
    await app.close();
  }
});

test("a Rust program is built with the toolchain chosen for its project", async (t) => {
  const main = 'fn main() {\n    println!("built with {}", env!("WHICH"));\n}\n';
  const build = 'fn main() {\n    let rustc = std::env::var("RUSTC").unwrap();\n    let out = std::process::Command::new(rustc).arg("--version").output().unwrap();\n    println!("cargo:rustc-env=WHICH={}", String::from_utf8_lossy(&out.stdout).trim());\n}\n';
  const app = await open({ "Cargo.toml": '[package]\nname = "which"\nversion = "0.1.0"\nedition = "2021"\n', "build.rs": build, "src/main.rs": main });
  const { page } = app;
  try {
    const settings = await toolchains(page);
    const chosen = await chooseLast(page, settings, /^Rust/, () => true);
    if (!chosen) return t.skip("no Rust on this machine");
    await settings.getByRole("button", { name: "Close" }).click();
    await run(page, "main.rs");
    await page.getByText(`built with rustc ${numbers(chosen)}`).first().waitFor(patient);
  } finally {
    await app.close();
  }
});

test("a C++ program is built with the compiler chosen for its project", async (t) => {
  // The compiler says which it is while it compiles; linking may fail with one older than the system.
  const main = '#pragma message("compiled by " __VERSION__)\n\nint main() {\n    return 0;\n}\n';
  const app = await open({ "main.cpp": main });
  const { page } = app;
  try {
    const settings = await toolchains(page);
    // Apple's is the one taken by itself on macOS.
    const chosen = await chooseLast(page, settings, /^C\/C\+\+/, (label) => !label.startsWith("Apple"));
    if (!chosen) return t.skip("no other compiler on this machine");
    await settings.getByRole("button", { name: "Close" }).click();
    await run(page, "main.cpp");
    await page.getByText(new RegExp(`compiled by .*${numbers(chosen).replaceAll(".", "\\.")}`)).first().waitFor(patient);
  } finally {
    await app.close();
  }
});

test("the page shows the SDKs of the project's own language, and keeps the choice in the project", async (t) => {
  const app = await open({ "main.py": "print(1)\n", "web/tool.js": "export {};\n" });
  const { page } = app;
  const file = join(app.project, ".devforge/toolchains.toml");
  try {
    const settings = await toolchains(page);
    const tabs = settings.getByRole("tab");
    await settings.getByRole("tab", { name: /^Python/, selected: true }).waitFor(patient);
    // What is nearest to the project's folder first, and what it has nothing to do with after it.
    assert.match((await tabs.allTextContents()).slice(0, 2).join(" "), /^Python.* Node\.js/);
    // Looked for without being asked to, and only these.
    const chosen = await chooseLast(page, settings, /^Python/, () => true);
    if (!chosen) return t.skip("no Python on this machine");
    assert.match((await settings.getByRole("tab", { name: /^JDK/ }).textContent()) ?? "", /^JDK\s*0$/);
    assert.equal(readFileSync(file, "utf8"), `[python]\nversion = "${numbers(chosen)}"\n`);
    if (process.env["CLICK_SHOTS"]) await page.screenshot({ path: join(process.env["CLICK_SHOTS"], "sdks-python.png") });
    await settings.getByRole("combobox", { name: "This project uses" }).click();
    await page.getByRole("option").first().click();
    await settings.getByRole("combobox", { name: "This project uses" }).getByText("Found automatically").waitFor();
    assert.equal(existsSync(file), false);
  } finally {
    await app.close();
  }
});

test("a project that asks for a Python nobody has is told so, about Python only", async () => {
  const app = await open({ "main.py": "print(1)\n", ".python-version": "3.99\n" });
  const { page } = app;
  try {
    await page.getByText("This project needs Python 3.99 (.python-version), which is not on this machine.").waitFor(patient);
    assert.equal(await page.getByText(/JDK|Java/).count(), 0);
    await page.getByRole("button", { name: "Choose…" }).click();
    const settings = page.getByRole("dialog", { name: "Settings" });
    await settings.getByRole("tab", { name: /^Python/, selected: true }).waitFor(patient);
  } finally {
    await app.close();
  }
});

test("the status bar shows the SDK of the file's language, and changes it", async (t) => {
  const app = await open({ "which.py": 'print("a")\n', "which.js": "export const which = 1;\n", "package.json": '{ "name": "which" }\n' });
  const { page } = app;
  const shows = (file: string) => page.getByRole("tree").first().getByRole("treeitem").filter({ hasText: file }).first().dblclick();
  try {
    await shows("which.js");
    const node = current(page).getByRole("button", { name: /^(No )?Node\.js/ });
    await node.waitFor(patient);
    await shows("which.py");
    const python = current(page).getByRole("button", { name: /^(No )?Python/ });
    await python.waitFor(patient);
    assert.equal(await node.count(), 0);
    // It looks for what is on this computer by itself.
    if (!(await current(page).getByRole("button", { name: /^Python \d/ }).waitFor(patient).then(() => true, () => false))) return t.skip("no Python on this machine");

    await python.click();
    const menu = page.getByRole("menu", { name: "This project uses" });
    await menu.getByRole("menuitemradio", { name: "Choose automatically", checked: true }).waitFor();
    if (process.env["CLICK_SHOTS"]) await page.screenshot({ path: join(process.env["CLICK_SHOTS"], "sdk-status.png") });
    await menu.getByRole("menuitemradio").nth(1).waitFor(patient);
    const last = menu.getByRole("menuitemradio").last();
    const version = numbers((await last.textContent()) ?? "");
    await last.click();
    await current(page).getByRole("button", { name: `Python ${version}` }).waitFor(patient);
    await page.getByText(`This project uses Python ${version}`).waitFor();
    assert.match(readFileSync(join(app.project, ".devforge/toolchains.toml"), "utf8"), new RegExp(`\\[python\\][^[]*${version.replaceAll(".", "\\.")}`));

    await python.click();
    await menu.getByRole("menuitemradio", { name: new RegExp(version.replaceAll(".", "\\.")), checked: true }).first().waitFor();
    await menu.getByRole("menuitemradio", { name: "Choose automatically" }).click();
    await page.getByText("Python is chosen automatically in this project").waitFor(patient);

    await python.click();
    await page.getByRole("button", { name: "Manage SDKs…" }).click();
    await page.getByRole("dialog", { name: "Settings" }).getByRole("tab", { name: /^Python/, selected: true }).waitFor(patient);
  } finally {
    await app.close();
  }
});
