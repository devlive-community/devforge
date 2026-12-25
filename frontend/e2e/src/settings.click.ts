import assert from "node:assert/strict";
import { test } from "node:test";

import { choose, open } from "./app.ts";

test("a changed setting keeps its page, whichever pages were looked at before", async () => {
  const app = await open({ "a.txt": "a\n" });
  try {
    const { page } = app;
    // Which pages the dialog asks the core for, and the AI page's answers come last.
    await page.evaluate(() => {
      const shell = window as unknown as { asked: string[]; __TAURI_INTERNALS__: { invoke: (command: string, args?: { message?: unknown }, options?: unknown) => Promise<unknown> } };
      shell.asked = [];
      const invoke = shell.__TAURI_INTERNALS__.invoke;
      shell.__TAURI_INTERNALS__.invoke = async (command, args, options) => {
        const sent = args?.message;
        const message = (typeof sent === "string" ? JSON.parse(sent) : sent) as { method?: string; params?: { id?: string } } | undefined;
        if (message?.method === "settings/page" && message.params?.id) {
          shell.asked.push(message.params.id);
          if (message.params.id === "ai") await new Promise((resolve) => setTimeout(resolve, 300));
        }
        return invoke(command, args, options);
      };
    });
    const asked = () => page.evaluate(() => (window as unknown as { asked: string[] }).asked.splice(0));
    const settings = page.getByRole("dialog", { name: "Settings" });
    const heading = (name: string) => settings.getByRole("heading", { name, exact: true });

    await choose(page, "File", "Settings…");
    await settings.getByRole("button", { name: "AI", exact: true }).click();
    await heading("AI").waitFor();
    await settings.getByRole("button", { name: "Close" }).click();
    await settings.waitFor({ state: "detached" });

    // Straight to another page, as search and notices do.
    await choose(page, "Navigate", "Search Everywhere…");
    await page.getByPlaceholder(/^Type to search/).fill("Java runtime");
    await page.getByRole("option", { name: /^Java runtime.*JVM/ }).first().click();
    await heading("JVM Bridge").waitFor();
    await page.waitForTimeout(500);
    assert.equal(await heading("JVM Bridge").count(), 1, "a late answer took the page over");
    await asked();

    const row = settings.locator("div.border-b", { hasText: "jvm-bridge.runtime" });
    await row.getByRole("combobox").click();
    await page.getByRole("option", { name: "Java on this machine" }).click();
    await row.getByText("Java on this machine").waitFor();
    await page.waitForTimeout(500);
    assert.deepEqual([...new Set(await asked())], ["jvm-bridge"]);
    assert.equal(await heading("JVM Bridge").count(), 1);
  } finally {
    await app.close();
  }
});
