// A project on another computer: the page here, the core in a real `devforge-server`. Only the
// connection between the two is short.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

import { choose, open, openFile } from "./app.ts";

const skip = process.env.CLICK_HOST ? "the host of another distribution runs its own core" : process.platform === "win32" ? "the connection is cut with pkill" : false;

test("a remote project is edited, and goes on after the connection was lost", { skip }, async () => {
  const app = await open({ "notes.txt": "one\n" }, { remote: true });
  const { page, project } = app;
  try {
    await page.getByText("far", { exact: true }).waitFor();
    await openFile(page, "notes.txt");
    await page.keyboard.type(" saved");
    await choose(page, "File", "Save All");
    const saved = () => readFileSync(join(project, "notes.txt"), "utf8");
    for (const end = Date.now() + 5_000; saved() === "one\n" && Date.now() < end; ) await page.waitForTimeout(50);
    assert.equal(saved(), "one saved\n");

    // The terminal is there too; its page, a plugin's, comes over the connection.
    const stripe = page.getByRole("navigation", { name: "Left tool windows" });
    await stripe.getByRole("button", { name: "Terminal" }).click();
    const screen = page.getByRole("region", { name: "Terminal", exact: true }).locator(".xterm-rows");
    await screen.getByText(/\S/).first().waitFor();
    await page.keyboard.type("echo $((40+2))answer");
    await page.keyboard.press("Enter");
    await screen.getByText("42answer").first().waitFor();

    await page.locator(".cm-line:visible").first().click();
    await page.keyboard.type(" unsaved");
    // What was typed is kept a moment later.
    await page.waitForTimeout(2_000);
    // What the page sends before it knows is refused.
    app.allow(/status of 400/);
    execFileSync("pkill", ["-KILL", "-P", String(app.host.pid), "devforge-server"]);
    const lost = page.getByRole("dialog", { name: "The connection to far was lost" });
    await lost.waitFor();
    await lost.getByRole("button", { name: "Reconnect" }).click();
    await lost.waitFor({ state: "detached" });
    await page.getByRole("menubar").waitFor();
    await page.locator(".cm-line:visible").filter({ hasText: "unsaved" }).waitFor();
    assert.equal(saved(), "one saved\n");
  } finally {
    await app.close();
  }
});
