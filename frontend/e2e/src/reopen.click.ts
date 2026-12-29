// Tabs closed by the user are opened again, the one closed last first, at the line they were left.
import { test } from "node:test";

import { choose, open, openFile } from "./app.ts";

test("closed tabs are opened again, at the line they were left", async () => {
  const text = Array.from({ length: 120 }, (_, i) => `line ${i + 1}`).join("\n");
  const app = await open({ "a.txt": text, "b.txt": "b\n" });
  const { page } = app;
  try {
    const tab = (name: string) => page.getByRole("tab", { name: new RegExp(`^${name}`) });
    await openFile(page, "a.txt");
    await choose(page, "Navigate", "Line…");
    await page.locator(".cm-goto-line input").fill("90");
    await page.keyboard.press("Enter");
    await page.locator(".cm-activeLine:visible", { hasText: "line 90" }).waitFor();
    await choose(page, "File", "Close Tab");
    await tab("a.txt").waitFor({ state: "detached" });
    await openFile(page, "b.txt");
    await choose(page, "File", "Close Tab");
    await tab("b.txt").waitFor({ state: "detached" });

    await choose(page, "File", "Reopen Closed Tab");
    await tab("b.txt").waitFor();
    await tab("b.txt").click({ button: "right" });
    await page.getByRole("menuitem", { name: "Reopen Closed Tab" }).click();
    await tab("a.txt").waitFor();
    await page.locator(".cm-activeLine:visible", { hasText: "line 90" }).waitFor();
    await choose(page, "File", "Reopen Closed Tab");
    await page.getByText("No tab was closed").waitFor();
  } finally {
    await app.close();
  }
});
