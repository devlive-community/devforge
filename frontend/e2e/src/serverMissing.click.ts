// A language whose server is not on this machine says so, whichever plugin it belongs to.
import { test } from "node:test";

import { open, openFile } from "./app.ts";

const LANGUAGES = {
  Lua: { file: "a.lua", text: "local x = 1\nprint(x)\n", says: /lua-language-server, the full Lua language server, was not found/ },
  PHP: { file: "a.php", text: "<?php\n$x = 1;\necho $x;\n", says: /Neither intelephense nor phpactor.* was found/ },
  Ruby: { file: "a.rb", text: "x = 1\nputs x\n", says: /Neither ruby-lsp nor solargraph.* was found/ },
};

for (const [name, { file, text, says }] of Object.entries(LANGUAGES)) {
  test(`${name} says that its language server is missing, once`, async () => {
    const second = file.replace("a.", "other.");
    const app = await open({ [file]: text, [second]: text }, { bare: true });
    const { page } = app;
    try {
      await openFile(page, file);
      const notice = page.getByText(says);
      await notice.waitFor();
      await page.getByRole("button", { name: "Open Settings", exact: true }).click();
      const settings = page.getByRole("dialog");
      await settings.getByText("Language server", { exact: true }).waitFor();
      await settings.getByRole("button", { name: "Close", exact: true }).click();
      await settings.waitFor({ state: "detached" });
      await page.locator("[role=status], [role=alert]").filter({ hasText: says }).getByRole("button", { name: "Close", exact: true }).click();
      await notice.waitFor({ state: "detached" });
      await openFile(page, second);
      await page.waitForTimeout(1000);
      if ((await notice.count()) > 0) throw new Error("told again");
    } finally {
      await app.close();
    }
  });
}
