// The class and method of the first line stay in sight while the text is scrolled.
import assert from "node:assert/strict";
import { test } from "node:test";

import { open, openFile } from "./app.ts";

test("the class and method of what is shown stay at the top, and lead back", async () => {
  const body = (name: string) => `    /** Counts for ${name}. */\n    int ${name}(int from) {\n${Array.from({ length: 80 }, (_, i) => `        from += ${i};\n`).join("")}        return from;\n    }\n`;
  const app = await open({ "Shop.java": `/** A Shop. */\npublic class Shop {\n${body("first")}\n${body("second")}}\n` });
  const { page } = app;
  try {
    await openFile(page, "Shop.java");
    const kept = page.locator(".cm-df-sticky button:visible");
    // The outline has come once the class can be folded.
    await page.locator(`.cm-foldGutter [title="Fold line"]`).first().waitFor();
    assert.equal(await kept.count(), 0);
    const scroll = (line: number) => page.locator(".cm-scroller:visible").evaluate((element, n) => (element.scrollTop = n * 20.8), line);
    await scroll(40);
    await kept.nth(1).waitFor();
    assert.deepEqual(await kept.allInnerTexts(), ["public class Shop {", "    int first(int from) {"]);
    assert.ok((await kept.first().locator(".cm-df-hl-keyword").count()) > 0, "they are colored");
    await scroll(130);
    await kept.filter({ hasText: "int second" }).waitFor();

    // The cursor is not left under them.
    const clear = async () => {
      const [cursor, last] = await Promise.all([page.locator(".cm-activeLine").boundingBox(), kept.last().boundingBox()]);
      return cursor && last && cursor.y >= last.y + last.height - 2 ? "" : `${cursor?.y} is under ${last?.y}`;
    };
    await page.locator(".cm-line:visible", { hasText: "from += 50;" }).click();
    for (let i = 0; i < 40; i += 1) await page.keyboard.press("ArrowUp");
    // The text is scrolled in the next frame.
    await page.waitForTimeout(80);
    assert.equal(await clear(), "");
    // Nor on the way up into the method before, whose line is one more than between them.
    for (let i = 0; i < 20; i += 1) {
      await page.keyboard.press("ArrowUp");
      await page.waitForTimeout(80);
      assert.equal(await clear(), "", `${i} lines further up`);
    }
    await scroll(130);

    await kept.filter({ hasText: "int second" }).click();
    await page.locator(".cm-activeLine", { hasText: "int second" }).waitFor();
  } finally {
    await app.close();
  }
});
