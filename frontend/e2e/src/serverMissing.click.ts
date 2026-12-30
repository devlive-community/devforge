// A language whose server is not on this machine offers to download it, whichever plugin it
// belongs to. Nothing is downloaded by these tests.
import { test } from "node:test";

import { open, openFile } from "./app.ts";

const ASK = { "network.downloads": "ask" };
/** What the plugin says after a refusal, or when what runs the server is not there either. */
const LANGUAGES = {
  Kotlin: { file: "a.kt", text: "fun main() {}\n", server: "kotlin-server", says: /kotlin-lsp, the Kotlin language server, was not found/ },
  Lua: { file: "a.lua", text: "local x = 1\nprint(x)\n", server: "lua-language-server", says: /the full Lua language server, was not found/ },
  PHP: { file: "a.php", text: "<?php\n$x = 1;\necho $x;\n", server: "phpactor", says: /Neither intelephense nor phpactor.* was found/, without: /needs PHP 8\.1/ },
  Ruby: { file: "a.rb", text: "x = 1\nputs x\n", server: "ruby-lsp", says: /Neither ruby-lsp nor solargraph.* was found/, without: /needs Ruby 3\.0/ },
};

for (const [name, language] of Object.entries(LANGUAGES)) {
  test(`${name} offers its language server, and again after a refusal`, async () => {
    const { file, text, server, says } = language;
    const second = file.replace("a.", "other.");
    const app = await open({ [file]: text, [second]: text }, { bare: true, settings: ASK });
    const { page } = app;
    try {
      await openFile(page, file).catch(() => undefined);
      const question = page.getByRole("dialog", { name: "Download a component?" });
      const banner = (said: RegExp) => page.locator("[role=status], [role=alert]").filter({ hasText: said });
      if ("without" in language) {
        const lacks = banner(language.without);
        await question.or(lacks).first().waitFor();
        if (await lacks.isVisible()) return;
      }
      await question.getByText(server).first().waitFor();
      await question.getByRole("button", { name: "Not Now", exact: true }).click();
      const notice = banner(says);
      await notice.getByRole("button", { name: "Open Settings", exact: true }).waitFor();
      await notice.getByRole("button", { name: "Download", exact: true }).click();
      await question.getByText(server).first().waitFor();
      await question.getByRole("button", { name: "Not Now", exact: true }).click();
      await notice.getByRole("button", { name: "Close", exact: true }).click();
      await notice.waitFor({ state: "detached" });
      await openFile(page, second);
      await page.waitForTimeout(1000);
      if ((await notice.count()) + (await question.count()) > 0) throw new Error("told again");
    } finally {
      await app.close();
    }
  });
}
