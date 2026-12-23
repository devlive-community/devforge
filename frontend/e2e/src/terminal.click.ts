// The terminal runs what is typed, and keeps it while another tool window is open.
import { test } from "node:test";

import { open } from "./app.ts";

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
