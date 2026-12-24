// Style sheets: their colors, and completion of properties and values, in Vue components too.
import { test } from "node:test";

import { open, openFile } from "./app.ts";

test("style sheets are colored and complete", async () => {
  const app = await open({
    "a.scss": "$gap: 4px;\n.card {\n  \n}\n",
    "b.vue": "<template>\n  <p>hi</p>\n</template>\n<style>\np {  }\n</style>\n",
  });
  const { page } = app;
  const list = page.locator(".cm-tooltip-autocomplete");
  const choose = async (typed: string, label: string) => {
    await page.keyboard.type(typed);
    await list.getByText(label, { exact: true }).first().waitFor();
    // A list that was just shown does not take keys yet.
    await page.waitForTimeout(200);
    await page.keyboard.press("Enter");
    await list.waitFor({ state: "detached" });
  };
  try {
    await openFile(page, "a.scss", 3);
    await page.locator(".cm-df-hl-property:visible", { hasText: ".card" }).waitFor();
    await choose("displa", "display");
    await choose("inline-fl", "inline-flex");
    await page.keyboard.type(";");
    await page.locator(".cm-line:visible", { hasText: "display: inline-flex;" }).waitFor();

    await openFile(page, "b.vue", 5);
    await page.keyboard.press("Home");
    for (let i = 0; i < 4; i += 1) await page.keyboard.press("ArrowRight");
    await choose("colo", "color");
    await choose("rebecc", "rebeccapurple");
    await page.locator(".cm-line:visible", { hasText: "p { color: rebeccapurple }" }).waitFor();
  } finally {
    await app.close();
  }
});
