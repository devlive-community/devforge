// A third-party program is downloaded only after the user agreed: the question before the Python
// language server, without one the user installed. Nothing is downloaded by these tests.
import { test } from "node:test";

import { choose, open } from "./app.ts";

const FILES = { "main.py": "total = 21 * 2\nprint(total)\n" };
const ASK = { "network.downloads": "ask" };
const patient = { timeout: 60_000 };

async function show(page: Awaited<ReturnType<typeof open>>["page"]): Promise<void> {
  await choose(page, "Navigate", "File…");
  await page.getByRole("dialog").getByRole("textbox").fill("main.py");
  await page.getByRole("dialog").getByText("main.py").first().waitFor();
  await page.keyboard.press("Enter");
}

test("the user is told what is downloaded, and declines it", async () => {
  const app = await open(FILES, { settings: ASK, bare: true });
  const { page } = app;
  try {
    await show(page);
    const question = page.getByRole("dialog", { name: "Download a component?" });
    await question.waitFor(patient);
    await question.getByText("Needed by “Python”", { exact: false }).waitFor();
    await question.getByText("Understands Python code", { exact: false }).waitFor();
    // What it is made of is there for who looks.
    await question.getByRole("button", { name: "Details" }).click();
    await question.getByText("registry.npmjs.org").waitFor();
    await question.getByText("MIT", { exact: true }).waitFor();
    // A key pressed by mistake answers nothing.
    await page.keyboard.press("Escape");
    await question.waitFor();
    await question.getByRole("button", { name: "Not Now" }).click();
    await question.waitFor({ state: "detached" });
    // The task says why, and asks again when it is started again.
    await page.getByRole("button", { name: /task/i }).first().click();
    await page.getByText("you chose not to", { exact: false }).first().waitFor(patient);
    await page.getByRole("button", { name: /^Retry/ }).first().click();
    await question.waitFor(patient);
    await question.getByRole("button", { name: "Not Now" }).click();
  } finally {
    await app.close();
  }
});

test("one of the user's own is named in the settings instead", async () => {
  const app = await open(FILES, { settings: ASK, bare: true });
  const { page } = app;
  try {
    await show(page);
    const question = page.getByRole("dialog", { name: "Download a component?" });
    await question.waitFor(patient);
    await question.getByRole("button", { name: "Use My Own…" }).click();
    await page.getByRole("dialog", { name: "Settings" }).getByText("Language server", { exact: false }).first().waitFor(patient);
  } finally {
    await app.close();
  }
});

test("nothing is asked or downloaded when the settings say never", async () => {
  const app = await open(FILES, { settings: { "network.downloads": "never" }, bare: true });
  const { page } = app;
  try {
    await show(page);
    await page.getByRole("button", { name: /task/i }).first().click(patient);
    await page.getByText("does not allow downloading", { exact: false }).first().waitFor(patient);
  } finally {
    await app.close();
  }
});
