// What a project brings for its own files: its Prettier, and Vue's type check.
import assert from "node:assert/strict";
import { cpSync, existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

import { choose, open, openFile } from "./app.ts";

// Answers as Prettier does; the project would have the real one installed.
const PRETTIER = `
module.exports = {
  async clearConfigCache() {},
  async getFileInfo() { return { ignored: false, inferredParser: "babel" }; },
  async resolveConfig() { return { singleQuote: true }; },
  async format(text, { singleQuote }) {
    if (text.includes("(")) throw Object.assign(new SyntaxError("Unexpected token"), { loc: {} });
    return singleQuote ? text.replaceAll('"', "'") : text;
  },
};
`;

test("a project's Prettier formats its files once it is allowed", async () => {
  const app = await open({
    "package.json": '{ "name": "shop", "devDependencies": { "prettier": "^3.0.0" } }\n',
    "node_modules/prettier/package.json": '{ "name": "prettier", "main": "index.js" }\n',
    "node_modules/prettier/index.js": PRETTIER,
    "a.js": 'let one = "1";\n',
    "b.js": "let two = (;\n",
  });
  const { page } = app;
  try {
    await openFile(page, "a.js");
    await choose(page, "Edit", "Reformat Code");
    await page.getByText("Allow the project’s tools first, then format again").waitFor();
    const ask = page.getByText("brings tools of its own");
    await ask.waitFor();
    await page.locator(".cm-line:visible", { hasText: 'let one = "1";' }).waitFor();
    await page.getByRole("button", { name: "Allow", exact: true }).click();
    await ask.waitFor({ state: "detached" });
    await choose(page, "Edit", "Reformat Code");
    await page.locator(".cm-line:visible", { hasText: "let one = '1';" }).waitFor();

    await openFile(page, "b.js");
    await choose(page, "Edit", "Reformat Code");
    await page.getByText("Prettier cannot read this file: it has a syntax error").waitFor();
  } finally {
    await app.close();
  }
});

test("a component of a project without vue-tsc says what it needs", async () => {
  const app = await open({ "package.json": "{}\n", "App.vue": "<template><p>Hi</p></template>\n" });
  try {
    await openFile(app.page, "App.vue");
    await app.page.getByText("uses the project’s vue-tsc").waitFor({ timeout: 30_000 });
    assert.equal(await app.page.getByText("brings tools of its own").count(), 0);
  } finally {
    await app.close();
  }
});

// A folder whose `node_modules` holds vue, vue-tsc and typescript: they are too large to stand in for.
const INSTALLED = process.env.CLICK_VUE;
const without = INSTALLED && existsSync(join(INSTALLED, "node_modules/vue-tsc")) ? false : "CLICK_VUE names no folder with vue-tsc";

test("a component is checked, completed and leads to what it uses", { skip: without }, async () => {
  const app = await open({
    "package.json": '{ "name": "shop" }\n',
    "tsconfig.json": '{ "files": [], "references": [{ "path": "./tsconfig.app.json" }] }\n',
    "tsconfig.app.json":
      '{ "compilerOptions": { "strict": true, "module": "ESNext", "moduleResolution": "bundler", "target": "ES2022", "lib": ["ES2022", "DOM"], "types": [] }, "include": ["src/**/*.ts", "src/**/*.vue"] }\n',
    "src/Card.vue": '<script setup lang="ts">\ndefineProps<{ title: string }>();\n</script>\n\n<template><b>{{ title }}</b></template>\n',
    "src/App.vue": `<script setup lang="ts">
import { ref } from "vue";
import Card from "./Card.vue";
const user = ref({ name: "a", age: 3 });
</script>

<template>
  <Card :title="user.age" />
  <p>{{ user.name }}</p>
</template>
`,
  });
  const { page } = app;
  const patient = { timeout: 60_000 };
  try {
    cpSync(join(INSTALLED ?? "", "node_modules"), join(app.project, "node_modules"), { recursive: true });
    await page.getByRole("treeitem", { name: "src" }).dblclick();
    await openFile(page, "App.vue");
    await page.getByRole("button", { name: "Allow", exact: true }).click(patient);
    const wrong = page.locator(".cm-lintRange-error:visible");
    await wrong.first().waitFor(patient);
    assert.deepEqual(await wrong.allTextContents(), ["title"]);

    // Completion knows the type inside the template.
    await page.locator(".cm-line:visible", { hasText: "{{ user.name }}" }).click();
    await page.keyboard.press("End");
    for (let i = 0; i < "name }}</p>".length; i++) await page.keyboard.press("ArrowLeft");
    for (let i = 0; i < 4; i++) await page.keyboard.press("Delete");
    await page.keyboard.press("Backspace");
    await page.keyboard.type(".");
    const list = page.locator(".cm-tooltip-autocomplete");
    await list.getByText("age", { exact: true }).waitFor(patient);
    await page.screenshot({ path: join(process.env.CLICK_SHOTS ?? app.project, "vue-completion.png") });
    await list.getByText("name", { exact: true }).click();
    await page.locator(".cm-line:visible", { hasText: "<p>{{ user.name }}</p>" }).waitFor();

    await page.locator(".cm-line:visible", { hasText: "<Card" }).getByText("Card").first().click({ modifiers: ["ControlOrMeta"] });
    await page.locator(".cm-line:visible", { hasText: "defineProps" }).waitFor();
    assert.match(readFileSync(join(app.project, "src/Card.vue"), "utf8"), /defineProps/);
  } finally {
    await app.close();
  }
});
