// Several projects in one window: each keeps its own files, tools and unsaved changes.
import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { test } from "node:test";

import { open, openFile, toolWindow } from "./app.ts";

test("a second project is added to the window, used and removed", async () => {
  const app = await open({ "web.txt": "the web side\n" });
  const { page } = app;
  try {
    const server = join(dirname(app.project), "server");
    mkdirSync(server);
    writeFileSync(join(server, "server.txt"), "the server side\n");
    // Puts it among the recent ones, which the menu offers: no folder dialog can be answered here
    // with a folder of the test's choice.
    await page.evaluate(async (path) => {
      const shell = (window as unknown as { __TAURI_INTERNALS__: { invoke(command: string, args: unknown): Promise<void> } }).__TAURI_INTERNALS__;
      await shell.invoke("dfp_send", { message: JSON.stringify({ type: "request", id: 987_654, method: "windowProjects/add", params: { path } }) });
    }, server);

    const frame = page.frameLocator("iframe[title=server]");
    await frame.getByRole("treeitem", { name: "server.txt" }).waitFor({ timeout: 60_000 });
    const tabs = frame.getByRole("tablist", { name: "Projects in this window" });
    assert.equal(await tabs.getByRole("tab", { name: "server" }).getAttribute("aria-selected"), "true");
    await frame.getByRole("treeitem", { name: "server.txt" }).dblclick();
    await frame.getByText("the server side").waitFor();
    await page.keyboard.type("changed ");
    await frame.getByText("changed the server side").waitFor();

    // Its terminal runs in it; what a terminal prints comes as bytes, not as messages.
    await frame.getByRole("navigation", { name: "Left tool windows" }).getByRole("button", { name: "Terminal" }).click();
    const screen = frame.getByRole("region", { name: "Terminal", exact: true });
    // The shell's prompt; the terminal has the focus.
    await screen.locator(".xterm-rows").getByText(/\S/).first().waitFor();
    await page.keyboard.type("basename $PWD | tr a-z A-Z\n");
    await screen.locator(".xterm-rows").getByText("SERVER", { exact: true }).waitFor();

    // The other one is as it was, and knows nothing of this.
    await tabs.getByRole("tab", { name: "demo" }).click();
    await page.locator("iframe[title=server]").waitFor({ state: "hidden" });
    await openFile(page, "web.txt");
    await page.getByText("the web side").waitFor();
    assert.equal(await page.getByRole("treeitem", { name: "server.txt" }).count(), 0);
    await toolWindow(page, "Terminal");

    const own = page.getByRole("tablist", { name: "Projects in this window" });
    await own.getByRole("tab", { name: "server" }).click();
    await frame.getByText("changed the server side").waitFor();
    await tabs.getByRole("tab", { name: "demo" }).click();
    await own.getByRole("button", { name: "Remove server from this window" }).click();
    await page.locator("iframe[title=server]").waitFor({ state: "detached" });
    await own.waitFor({ state: "detached" });

    // It is offered again, and has kept what was not saved.
    await page.getByRole("button", { name: "Projects menu" }).click();
    await page.getByRole("menuitem", { name: "Add Recent Project" }).click();
    await page.getByRole("menuitem", { name: "server" }).click();
    await frame.getByText("changed the server side").waitFor({ timeout: 60_000 });
  } finally {
    await app.close();
  }
});
