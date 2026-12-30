import assert from "node:assert/strict";
import { writeFileSync } from "node:fs";
import { test } from "node:test";

import { choose, open, slow } from "./app.ts";

test("everything about AI is on one page, plugins' settings too", async () => {
  const app = await open({ "a.txt": "a\n" });
  try {
    const { page } = app;
    await choose(page, "File", "Settings…");
    const settings = page.getByRole("dialog", { name: "Settings" });
    const pages = settings.getByRole("navigation");
    await pages.getByRole("button", { name: "AI", exact: true }).click();
    // The providers' addresses are with the models, not on pages of their own.
    const own = settings.getByRole("region", { name: "Claude", exact: true });
    await own.getByText("ai-anthropic.fallbacks").waitFor();
    assert.equal(await pages.getByRole("button", { name: "Claude", exact: true }).count(), 0);
    await own.getByRole("switch").click();
    await own.getByLabel("Changed from the default").waitFor();

    await settings.getByRole("tab", { name: "Agent", exact: true }).click();
    await settings.getByText("ai.agentMode", { exact: true }).waitFor();
    assert.equal(await settings.getByText("ai.web", { exact: true }).count(), 0);
    await settings.getByRole("tab", { name: "Tools and MCP" }).click();
    await settings.getByText("ai.mcpServers", { exact: true }).waitFor();
    // Nothing here is from an organization; another distribution may have a plugin for that.
    if (!process.env.CLICK_HOST) assert.equal(await settings.getByRole("tab", { name: "Organization" }).count(), 0);
    await settings.getByRole("tab", { name: "Models and Keys" }).click();
    await settings.getByRole("button", { name: "Open Accounts" }).click();
    await pages.locator("[aria-current=page]", { hasText: "Accounts" }).waitFor();
    await settings.getByRole("button", { name: "Close" }).click();
    await settings.waitFor({ state: "detached" });

    // A setting that is found opens the part it is in.
    await choose(page, "Navigate", "Search Everywhere…");
    await page.getByPlaceholder(/^Type to search/).fill("Highest agent mode");
    await page.getByRole("option", { name: /^Highest agent mode/ }).first().click();
    await settings.getByRole("tab", { name: "Agent", exact: true, selected: true }).waitFor();
  } finally {
    await app.close();
  }
});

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

test("the interface grows, shrinks and gets its size back", async () => {
  const app = await open({ "a.txt": "one\n" });
  try {
    const { page } = app;
    const size = page.getByRole("dialog").getByRole("textbox", { name: "Interface size (%)" });
    const shown = async (percent: string) => {
      await choose(page, "File", "Settings…");
      await page.getByRole("dialog").getByText("Appearance", { exact: true }).first().click();
      await size.waitFor();
      assert.equal(await size.inputValue(), percent);
      await page.getByRole("dialog").getByRole("button", { name: "Close" }).first().click();
    };
    await choose(page, "Window", "Zoom In");
    await choose(page, "Window", "Zoom In");
    await shown("125");
    await choose(page, "Window", "Zoom Out");
    await shown("110");
    await choose(page, "Window", "Reset Zoom");
    await shown("100");
  } finally {
    await app.close();
  }
});

test("a color theme made for another editor is imported, chosen and removed", async () => {
  const app = await open({ "a.txt": "a\n" });
  const { page } = app;
  try {
    // The dialog for a file gives the one saved last.
    await choose(page, "File", "Export Settings…");
    const told = await page.getByText("Settings exported to").first().innerText();
    const file = told.slice("Settings exported to ".length);
    const theme = { name: "Night Shift", type: "dark", colors: { "editor.background": "#102030", "editor.foreground": "#ddeeff" }, tokenColors: [] };
    writeFileSync(file, `// Made elsewhere.\n${JSON.stringify(theme)}`);

    await choose(page, "File", "Settings…");
    const settings = page.getByRole("dialog", { name: "Settings" });
    await settings.getByRole("navigation").getByRole("button", { name: "Appearance", exact: true }).click();
    await settings.getByRole("button", { name: "Import…" }).click();
    const remove = settings.getByRole("button", { name: "Remove the theme Night Shift" });
    await remove.waitFor();
    const surface = () => page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue("--df-surface").trim());
    await page.waitForFunction(() => document.documentElement.classList.contains("dark"));
    assert.equal(await surface(), "#102030");

    await remove.click();
    await remove.waitFor({ state: "detached" });
    await settings.getByRole("combobox").filter({ hasText: "System" }).first().waitFor();
    assert.notEqual(await surface(), "#102030");

    writeFileSync(file, "{}");
    await settings.getByRole("button", { name: "Import…" }).click();
    await page.getByText("is not a color theme").waitFor();
  } finally {
    await app.close();
  }
});

test("the list of pages says that it loads, and can be asked for again when it fails", async () => {
  const app = await open({ "a.txt": "a\n" });
  try {
    const { page } = app;
    app.allow(/settings\/pages/);
    await page.evaluate(() => {
      const shell = window as unknown as { go: () => void; __TAURI_INTERNALS__: { invoke: (command: string, args?: { message?: unknown }, options?: unknown) => Promise<unknown> } };
      const held = new Promise<void>((resolve) => (shell.go = resolve));
      let asked = 0;
      const invoke = shell.__TAURI_INTERNALS__.invoke;
      shell.__TAURI_INTERNALS__.invoke = async (command, args, options) => {
        const sent = args?.message;
        const message = (typeof sent === "string" ? JSON.parse(sent) : sent) as { method?: string } | undefined;
        if (message?.method === "settings/pages") {
          asked += 1;
          await held;
          if (asked === 1) throw new Error("settings/pages is held back");
        }
        return invoke(command, args, options);
      };
    });
    await choose(page, "File", "Settings…");
    const settings = page.getByRole("dialog", { name: "Settings" });
    await settings.getByRole("status").getByText("Loading…").waitFor();
    // Nothing to be pushed down meanwhile.
    assert.equal(await settings.getByRole("navigation").count(), 0);

    await page.evaluate(() => (window as unknown as { go: () => void }).go());
    await settings.getByRole("alert").waitFor();
    await settings.getByRole("navigation").getByRole("button", { name: "Accounts" }).waitFor();
    await settings.getByRole("button", { name: "Try Again" }).click();
    await settings.getByRole("navigation").getByRole("button", { name: "Appearance" }).waitFor();
    assert.equal(await settings.getByRole("alert").count(), 0);
    await settings.getByText("appearance.theme", { exact: true }).waitFor();
  } finally {
    await app.close();
  }
});

test("a page that takes its time shows the loading mark, not the page before", async () => {
  const app = await open({ "a.txt": "one\n" });
  const { page } = app;
  try {
    await choose(page, "File", "Settings…");
    const dialog = page.getByRole("dialog", { name: "Settings" });
    await dialog.getByText("appearance.theme", { exact: true }).waitFor();
    await slow(page, 800);
    await dialog.getByRole("button", { name: "Languages", exact: true }).click();
    const busy = dialog.getByRole("status").locator("picture");
    await busy.waitFor();
    assert.equal(await dialog.getByText("appearance.theme", { exact: true }).count(), 0);
    // Then the mark of the setting that asks who provides what.
    await dialog.getByText("languages.routes", { exact: true }).waitFor();
    await busy.waitFor();
    await busy.waitFor({ state: "detached" });
  } finally {
    await app.close();
  }
});
