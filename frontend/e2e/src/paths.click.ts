import assert from "node:assert/strict";
import { chmodSync, mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

import { choose, open } from "./app.ts";

test("programs in the settings are found, chosen and told when they are gone", async () => {
  const ending = process.platform === "win32" ? ".exe" : "";
  const folder = realpathSync(mkdtempSync(join(tmpdir(), "devforge-tools-")));
  const put = (path: string) => {
    const program = join(folder, path + ending);
    mkdirSync(join(program, ".."), { recursive: true });
    writeFileSync(program, "#!/bin/sh\n");
    chmodSync(program, 0o755);
    return program;
  };
  const [found, other] = [put("found/cmake"), put("other/bin/cmake")];
  const app = await open({ "main.cpp": "int main() {}\n" }, { programs: join(folder, "found") });
  try {
    const { page } = app;
    await choose(page, "File", "Settings…");
    const settings = page.getByRole("dialog", { name: "Settings" });
    await settings.getByRole("button", { name: "C/C++", exact: true }).click();
    const row = settings.locator("div.border-b", { hasText: "cpp.cmake" });
    const field = row.getByRole("textbox");
    await row.getByText(`Found: ${found}`).waitFor();

    // A folder the program is in will do.
    await field.fill(join(folder, "other"));
    await field.press("Enter");
    await row.getByText(`In use: ${other}`).waitFor();

    await field.fill(join(folder, "gone"));
    await field.press("Enter");
    await row.getByText(`Nothing usable at ${join(folder, "gone")}`).waitFor();

    // What was found is offered, and so are the system's dialogs.
    await row.getByRole("button", { name: "Browse" }).click();
    await page.getByRole("menuitem", { name: "Choose the program…" }).waitFor();
    await page.getByRole("menuitem", { name: "Choose a folder…" }).waitFor();
    await page.getByRole("menuitem", { name: found, exact: true }).click();
    await row.getByText(`In use: ${found}`).waitFor();
    assert.equal(await field.inputValue(), found);

    await row.getByRole("button", { name: "Reset to default" }).click();
    await row.getByText(`Found: ${found}`).waitFor();
    assert.equal(await field.inputValue(), "");
  } finally {
    await app.close();
    rmSync(folder, { recursive: true, force: true });
  }
});
