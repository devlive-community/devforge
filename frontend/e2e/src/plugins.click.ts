// The plugins page of the settings.
import { test } from "node:test";

import { choose, open } from "./app.ts";

test("a plugin that cannot be loaded says why, by its name", async () => {
  const app = await open({ "a.txt": "" }, { without: ["java"] });
  const { page } = app;
  try {
    await choose(page, "File", "Settings…");
    const settings = page.getByRole("dialog", { name: "Settings" });
    await settings.getByText("Plugins", { exact: true }).first().click();
    const row = settings.getByRole("listitem").filter({ hasText: "Lombok" });
    await row.getByText(/^Lombok needs org\.devlive\.devforge\.java .*; org\.devlive\.devforge\.java is not available$/).waitFor();
  } finally {
    await app.close();
  }
});
