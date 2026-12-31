// What a project uses from others is beside its own files in the tree, and an opened file of a
// library is found there.
import assert from "node:assert/strict";
import { join } from "node:path";
import { test } from "node:test";

import type { Page } from "playwright-core";

import { open } from "./app.ts";

const ID = "com.example.toy";
const MANIFEST = `schema = 1
[plugin]
id = "${ID}"
name = "plugin.name"
version = "1.0.0"
runtime = "process"
entry = "bin/toy"
[compatibility]
platform = ">=0.3.0"

[[extensions."org.devlive.devforge.platform.projectLibraries"]]
id = "toy"
impl = "libraries"
patterns = ["toy.lock"]
`;
// A process as small as can be: it only knows the folder of one library, beside itself.
const PROCESS = `#!/usr/bin/env node
let rest = Buffer.alloc(0);
const libraries = [{ name: "shapes 1.2", classes: [require("node:path").join(__dirname, "..", "shapes")] }];
process.stdin.on("data", (data) => {
  rest = Buffer.concat([rest, data]);
  for (;;) {
    const head = rest.indexOf("\\r\\n\\r\\n");
    const length = head < 0 ? 0 : Number(/length: (\\d+)/i.exec(rest.subarray(0, head).toString())[1]);
    if (head < 0 || rest.length < head + 4 + length) return;
    const { id, method, params } = JSON.parse(rest.subarray(head + 4, head + 4 + length));
    rest = rest.subarray(head + 4 + length);
    if (method === "exit") process.exit();
    if (id === undefined) continue;
    const result = method === "initialize" ? { name: "toy" } : params?.method === "libraries" ? { libraries } : null;
    const body = JSON.stringify({ jsonrpc: "2.0", id, result });
    process.stdout.write("Content-Length: " + Buffer.byteLength(body) + "\\r\\n\\r\\n" + body);
  }
});
`;
const OWN = {
  [ID]: {
    "plugin.toml": MANIFEST,
    "locales/en.json": JSON.stringify({ "plugin.name": "Toy" }),
    "bin/toy": PROCESS,
    "shapes/round/circle.txt": "a circle",
    "shapes/readme.txt": "shapes",
  },
};
const FILES = { "toy.lock": "", "src/main.txt": "uses a circle" };
const shots = process.env.CLICK_SHOTS;
const tree = (page: Page) => page.getByRole("tree").first();
const row = (page: Page, name: string) => tree(page).getByText(name, { exact: true });
const level = (page: Page, depth: number) => tree(page).locator(`[aria-level="${depth}"]`);
const title = (page: Page, name: string) => page.getByRole("region", { name: "Project" }).getByRole("button", { name, exact: true });

test("libraries are beside the project's folder, and their opened files are found", { skip: process.platform === "win32" }, async () => {
  const app = await open(FILES, { own: OWN });
  const { page } = app;
  try {
    // Two items at the top; the project's folder is open.
    await row(page, "toy.lock").waitFor();
    await row(page, "External Libraries").waitFor();
    assert.equal(await level(page, 1).count(), 2);
    assert.equal(await level(page, 1).first().getAttribute("aria-expanded"), "true");

    await row(page, "External Libraries").dblclick();
    await row(page, "shapes 1.2").dblclick();
    await row(page, "round").dblclick();
    await row(page, "circle.txt").dblclick();
    await page.locator(".cm-line").filter({ hasText: "a circle" }).waitFor();

    // It can be looked at, not changed.
    await row(page, "circle.txt").click({ button: "right" });
    await page.getByRole("menuitem", { name: "Copy Path" }).waitFor();
    for (const name of ["Delete…", "Rename…", "Cut", "Paste"]) assert.equal(await page.getByRole("menuitem", { name }).count(), 0, name);
    await page.keyboard.press("Escape");

    // Closed, its place is found again.
    await title(page, "Collapse All").click();
    await row(page, "circle.txt").waitFor({ state: "hidden" });
    await row(page, "toy.lock").waitFor();
    await title(page, "Select Opened File").click();
    await tree(page).getByRole("treeitem", { selected: true }).getByText("circle.txt", { exact: true }).waitFor();
    if (shots) await page.screenshot({ path: join(shots, "libraries.png") });

    // The project's folder itself stays where it is.
    await level(page, 1).first().click({ button: "right" });
    await page.getByRole("menuitem", { name: "Copy Path" }).waitFor();
    assert.equal(await page.getByRole("menuitem", { name: "Delete…" }).count(), 0);
    await page.keyboard.press("Escape");

    // The setting leaves them out.
    await title(page, "Options").click();
    await page.getByRole("menuitemcheckbox", { name: "Show External Libraries" }).click();
    await row(page, "External Libraries").waitFor({ state: "hidden" });
    await row(page, "toy.lock").waitFor();
  } finally {
    await app.close();
  }
});
