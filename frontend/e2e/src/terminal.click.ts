// The terminal runs what is typed, and keeps it while another tool window is open.
import assert from "node:assert/strict";
import { test } from "node:test";

import { open, toolWindow } from "./app.ts";

test("a terminal runs a command and still shows it after another tool window", async () => {
  const app = await open({ "notes.txt": "one\n" });
  const { page } = app;
  try {
    const stripe = page.getByRole("navigation", { name: "Left tool windows" });
    const terminal = page.getByRole("region", { name: "Terminal", exact: true });
    await stripe.getByRole("button", { name: "Terminal" }).click();
    const screen = terminal.locator(".xterm-rows");
    // The shell's prompt.
    await screen.getByText(/\S/).first().waitFor();
    // The answer is not part of what is typed.
    await page.keyboard.type("echo $((40+2))answer");
    await page.keyboard.press("Enter");
    await screen.getByText("42answer").first().waitFor();

    await stripe.getByRole("button", { name: "Git Log" }).click();
    await terminal.waitFor({ state: "detached" });
    await stripe.getByRole("button", { name: "Terminal" }).click();
    await screen.getByText("42answer").first().waitFor();
    await page.keyboard.type("echo $((50+3))again");
    await page.keyboard.press("Enter");
    await screen.getByText("53again").first().waitFor();
  } finally {
    await app.close();
  }
});

test("a file named in the terminal opens at its line, and terminals stand side by side", async () => {
  const app = await open({ "src/deep/notes.txt": "one\ntwo\nthree\n" });
  const { page } = app;
  try {
    await toolWindow(page, "Terminal");
    const panel = page.getByRole("region", { name: "Terminal", exact: true });
    const screens = panel.locator("[data-terminal]:visible");
    await screens.locator(".xterm-rows").getByText(/\S/).first().waitFor();
    // Written in two parts, so that the command itself names no file.
    await page.keyboard.type("echo at deep/no''tes.txt:3:2");
    await page.keyboard.press("Enter");
    const line = screens.locator(".xterm-rows > div").filter({ hasText: /^at deep\/notes\.txt:3:2/ });
    await line.waitFor();
    const box = (await line.boundingBox())!;
    const wide = await line.evaluate((row) => {
      const range = document.createRange();
      range.selectNodeContents(row);
      return range.getBoundingClientRect().width;
    });
    const at = { x: box.x + Math.min(wide, 27 * 8) / 2, y: box.y + box.height / 2 };
    await page.mouse.move(at.x - 5, at.y);
    await page.mouse.move(at.x, at.y);
    // The link shows once the core said that the file is there.
    await panel.locator(".xterm-cursor-pointer").first().waitFor();
    await page.mouse.click(at.x, at.y);
    await page.getByRole("tab", { name: "notes.txt" }).waitFor();
    await page.locator(".cm-activeLine", { hasText: "three" }).waitFor();

    await panel.getByRole("button", { name: "Split Terminal" }).click();
    await panel.getByRole("separator", { name: "Resize terminals" }).waitFor();
    assert.equal(await screens.count(), 2);
    assert.equal(await panel.getByRole("tab").count(), 1);
    // The new one takes the keys.
    const right = screens.nth(1);
    await right.locator(".xterm-rows").getByText(/\S/).first().waitFor();
    await page.keyboard.type("echo $((40+2))right");
    await page.keyboard.press("Enter");
    await right.getByText("42right").first().waitFor();
    assert.equal(await screens.nth(0).getByText("42right").count(), 0);

    const border = panel.getByRole("separator", { name: "Resize terminals" });
    const before = (await right.boundingBox())!.width;
    await border.focus();
    await page.keyboard.press("ArrowLeft");
    await page.waitForFunction(([was]) => {
      const views = [...document.querySelectorAll<HTMLElement>("[data-terminal]")].filter((view) => view.offsetWidth > 0);
      return views.length === 2 && views[1]!.offsetWidth > was! + 10;
    }, [before]);

    await right.locator(".xterm-screen").click();
    await panel.getByRole("button", { name: "Close Terminal" }).click();
    await border.waitFor({ state: "detached" });
    assert.equal(await screens.count(), 1);
    await screens.getByText("at deep/notes.txt:3:2").first().waitFor();
  } finally {
    await app.close();
  }
});

test("the terminal marks how commands ended, goes between them and follows the folder", async () => {
  const app = await open({ "deep/inner/notes.txt": "one\ntwo\n" });
  const { page } = app;
  try {
    await toolWindow(page, "Terminal");
    const panel = page.getByRole("region", { name: "Terminal", exact: true });
    const screens = panel.locator("[data-terminal]:visible");
    const rows = screens.locator(".xterm-rows");
    await rows.getByText(/\S/).first().waitFor();
    const run = async (command: string) => {
      await page.keyboard.type(command);
      await page.keyboard.press("Enter");
    };
    await run("cd deep/inner");
    await panel.getByRole("img", { name: "Succeeded" }).first().waitFor();
    await run("(exit 3)");
    const failed = panel.getByRole("img", { name: "Failed with code 3" });
    await failed.waitFor();

    // Named from the folder gone to.
    await run("echo at ./no''tes.txt:2");
    const line = rows.locator(":scope > div").filter({ hasText: /^at \.\/notes\.txt:2/ });
    await line.waitFor();
    const box = (await line.boundingBox())!;
    await page.mouse.move(box.x + 60, box.y + box.height / 2);
    await page.mouse.move(box.x + 70, box.y + box.height / 2);
    await panel.locator(".xterm-cursor-pointer").first().waitFor();
    await page.mouse.click(box.x + 70, box.y + box.height / 2);
    await page.getByRole("tab", { name: "notes.txt" }).waitFor();

    await screens.locator(".xterm-screen").click();
    await run("seq 1 200");
    await rows.getByText("200", { exact: true }).waitFor();
    await failed.waitFor({ state: "hidden" });
    await panel.getByRole("button", { name: "Previous Command" }).click();
    await rows.locator(":scope > div").first().filter({ hasText: "seq 1 200" }).waitFor();
    await panel.getByRole("button", { name: "Previous Command" }).click();
    await rows.locator(":scope > div").first().filter({ hasText: "echo at" }).waitFor();
    await panel.getByRole("button", { name: "Next Command" }).click();
    await rows.locator(":scope > div").first().filter({ hasText: "seq 1 200" }).waitFor();

    // One beside it starts in the same folder.
    await panel.getByRole("button", { name: "Split Terminal" }).click();
    const right = screens.nth(1);
    await right.locator(".xterm-rows").getByText(/\S/).first().waitFor();
    await run("ls");
    await right.getByText("notes.txt").first().waitFor();
  } finally {
    await app.close();
  }
});
