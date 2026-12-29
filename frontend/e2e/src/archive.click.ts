// Archives: their files listed, opened, and read by the Agent.
import assert from "node:assert/strict";
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

import { open } from "./app.ts";
import { type Asked, model, settings } from "./model.ts";
import { zip } from "./zip.ts";

const DOT = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==", "base64");
const inner = zip({ "deep/inside.txt": "found deep inside\n" });
const archive = (extra: Record<string, string> = {}): Buffer =>
  zip({ "docs/guide/read.md": "# The guide\n", "docs/dot.png": DOT, "lib/inner.jar": inner, "data.bin": "\0\x01\x02", "notes.txt": "the limit is seven\n", ...extra });

test("the files of an archive are listed, found and opened", async () => {
  const app = await open({ "a.txt": "one\n" });
  const { page, project } = app;
  try {
    writeFileSync(join(project, "all.zip"), archive());
    await page.getByRole("treeitem", { name: "all.zip" }).dblclick();
    const list = page.getByRole("tree", { name: "all.zip" }).locator("visible=true");
    const back = () => page.getByRole("tab", { name: "all.zip" }).click();
    const row = (name: string) => list.getByRole("treeitem", { name, exact: true });
    await row("notes.txt").waitFor();
    await page.getByText(/^5 files, /).waitFor();
    assert.equal(await row("docs").getAttribute("aria-expanded"), "false");

    await row("notes.txt").dblclick();
    await page.getByText("the limit is seven").waitFor();
    await back();

    await row("docs").dblclick();
    await row("dot.png").dblclick();
    await page.getByRole("img", { name: "dot.png" }).waitFor();
    await back();

    // With the keyboard, and what was open stays so.
    await row("lib").click();
    await page.keyboard.press("ArrowRight");
    await page.keyboard.press("ArrowRight");
    await page.keyboard.press("Enter");
    const nested = page.getByRole("tree", { name: "inner.jar" });
    // The only folder is open from the start.
    await nested.getByRole("treeitem", { name: "inside.txt" }).dblclick();
    await page.getByText("found deep inside").waitFor();
    await back();

    const find = page.getByRole("textbox", { name: "Find files" }).locator("visible=true");
    await find.fill("guide READ");
    await row("docs/guide/read.md").waitFor();
    assert.equal(await list.getByRole("treeitem").count(), 1);
    await find.fill("nothing");
    await page.getByText("No file is found").waitFor();
    await find.fill("");

    writeFileSync(join(project, "all.zip"), archive({ "added.txt": "new\n" }));
    await row("added.txt").waitFor({ timeout: 10_000 });

    writeFileSync(join(project, "no.zip"), "looks like text\n");
    await page.getByRole("treeitem", { name: "no.zip" }).dblclick();
    await page.getByText(/^The archive .*no\.zip is damaged/).waitFor();
  } finally {
    await app.close();
  }
});

test("the agent lists an archive and reads a file in it", async () => {
  const seen: Asked[] = [];
  const paths = ["all.zip", "all.zip!/notes.txt", "all.zip!/lib/inner.jar!/deep/inside.txt", "all.zip!/.env"];
  const { server, url } = await model((asked) => {
    seen.push(asked);
    const path = paths[seen.length - 1];
    return path
      ? { delta: { role: "assistant", tool_calls: [{ index: 0, id: `c${seen.length}`, type: "function", function: { name: "read_file", arguments: JSON.stringify({ path }) } }] }, finish: "tool_calls" }
      : { delta: { role: "assistant", content: "Read." }, finish: "stop" };
  });
  const app = await open({ "a.txt": "one\n", ".devforge/aiignore": ".env\n" }, { settings: settings(url) });
  const { page, project } = app;
  try {
    writeFileSync(join(project, "all.zip"), archive({ ".env": "SECRET=1\n" }));
    await page.getByRole("treeitem", { name: "all.zip" }).dblclick();
    await page.getByRole("button", { name: "Ask the Agent" }).click();
    const window = page.getByRole("region", { name: "AI Agent", exact: true });
    await window.getByRole("textbox", { name: "Task" }).pressSequentially("Look into it");
    await window.getByRole("button", { name: "Start", exact: true }).click();
    await window.getByText("Read.", { exact: true }).waitFor({ timeout: 30_000 });
    const told = seen.at(-1)?.messages.filter((message) => message.role === "tool").map((message) => JSON.stringify(message.content)) ?? [];
    assert.match(told[0] ?? "", /Archive with 6 files.*notes\.txt/);
    assert.match(told[1] ?? "", /the limit is seven/);
    assert.match(told[2] ?? "", /found deep inside/);
    assert.doesNotMatch(told.join("\n"), /SECRET=1/);
  } finally {
    await app.close();
    server.close();
  }
});
