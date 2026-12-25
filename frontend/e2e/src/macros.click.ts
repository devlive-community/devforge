// Recording a macro, playing it as one step for undo, keeping it by name; and focus mode.
import assert from "node:assert/strict";
import { test } from "node:test";

import type { Page } from "playwright-core";

import { choose, open, openFile } from "./app.ts";

const text = async (page: Page) => (await page.locator(".cm-line:visible").allTextContents()).join("\n");

async function reads(page: Page, wanted: string): Promise<void> {
  let now = "";
  for (const end = Date.now() + 10_000; Date.now() < end; await page.waitForTimeout(50)) {
    now = await text(page);
    if (now === wanted) return;
  }
  assert.equal(now, wanted);
}

async function macros(page: Page, item: string): Promise<void> {
  await page.getByRole("menubar").getByRole("menuitem", { name: "Edit", exact: true }).click();
  await page.getByRole("menuitem", { name: "Macros", exact: true }).hover();
  await page.getByRole("menuitem").filter({ has: page.getByText(item, { exact: true }) }).click();
}

test("a macro is recorded, played, undone in one step and kept by name", async () => {
  const app = await open({ "list.txt": "one\ntwo\nthree\nfour\n" });
  const { page } = app;
  try {
    await openFile(page, "list.txt");
    await macros(page, "Start or Stop Recording");
    const stop = page.getByRole("button", { name: "Recording a macro. Stop" });
    await stop.waitFor();
    await page.keyboard.press("Home");
    await page.keyboard.type("- ");
    await page.keyboard.press("End");
    await page.keyboard.type("(x)");
    await page.keyboard.press("ArrowDown");
    await reads(page, "- one(x)\ntwo\nthree\nfour\n");
    await stop.click();
    await page.getByText("The macro was recorded").waitFor();

    await macros(page, "Play Last Macro");
    await reads(page, "- one(x)\n- two(x)\nthree\nfour\n");

    await macros(page, "Macros…");
    const dialog = page.getByRole("dialog", { name: "Macros" });
    await dialog.getByText("“- ”").waitFor();
    await dialog.getByRole("textbox", { name: "Name to save it under" }).fill("list item");
    await dialog.getByRole("button", { name: "Save", exact: true }).click();
    const times = dialog.getByRole("textbox", { name: "Times to play" });
    await times.fill("0");
    await dialog.getByText("Write a number from 1 to 1000").waitFor();
    await times.fill("2");
    await dialog.getByRole("button", { name: "Play list item" }).click();
    await reads(page, "- one(x)\n- two(x)\n- three(x)\n- four(x)\n");
    await page.keyboard.press("ControlOrMeta+z");
    await reads(page, "- one(x)\n- two(x)\nthree\nfour\n");

    await macros(page, "Macros…");
    await dialog.getByRole("button", { name: "Delete Last recorded" }).click();
    await dialog.getByText("Last recorded").waitFor({ state: "detached" });
    await dialog.getByText("list item").waitFor();
    await dialog.getByRole("button", { name: "Close" }).click();
    await macros(page, "Play Last Macro");
    await page.getByText("No macro was recorded yet").waitFor();
  } finally {
    await app.close();
  }
});

test("focus mode leaves the editor and gives everything back", async () => {
  const app = await open({ "a.txt": "a\n" });
  const { page } = app;
  try {
    await openFile(page, "a.txt");
    const stripe = page.getByRole("navigation", { name: "Left tool windows" });
    const project = page.getByRole("region", { name: "Project", exact: true });
    await choose(page, "Window", "Focus Mode");
    await project.waitFor({ state: "hidden" });
    await stripe.waitFor({ state: "hidden" });
    await page.locator(".cm-content:visible").waitFor();
    await page.getByRole("button", { name: "Leave Focus Mode" }).click();
    await project.waitFor();
    await stripe.waitFor();
  } finally {
    await app.close();
  }
});
