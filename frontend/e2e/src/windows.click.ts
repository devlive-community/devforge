// Every tool window and every settings page opens and shows something.
import assert from "node:assert/strict";
import { test } from "node:test";

import { choose, open, openFile, settled } from "./app.ts";

/** Whether `item` of an open menu is a tool window: not the title bar's menus, nor the choice of buttons. */
const titlesMayBe = (item: string) => !["File", "Edit", "View", "Navigate", "Code", "Refactor", "Build", "Run", "Tools", "VCS", "Git", "Window", "Help", "Choose Buttons…"].includes(item.trim());

test("every tool window opens and closes", async () => {
  const app = await open({ "notes.txt": "one\n" });
  const { page } = app;
  try {
    for (const side of ["Left tool windows", "Right tool windows"]) {
      const stripe = page.getByRole("navigation", { name: side });
      await stripe.getByRole("button").first().waitFor();
      const more = stripe.getByRole("button", { name: "More tool windows", exact: true });
      const titles: string[] = [];
      for (const button of await stripe.getByRole("button").all()) titles.push((await button.getAttribute("aria-label")) ?? "");
      if (titles.includes("More tool windows")) {
        titles.splice(titles.indexOf("More tool windows"), 1);
        await more.click();
        titles.push(...(await page.getByRole("menuitem").allInnerTexts()).filter((item) => titlesMayBe(item)));
        await page.keyboard.press("Escape");
      }
      for (const title of new Set(titles)) {
        const button = stripe.getByRole("button", { name: title, exact: true });
        const region = page.getByRole("region", { name: title, exact: true });
        if ((await region.count()) === 0) {
          if (await button.isVisible()) await button.click();
          else {
            await more.click();
            await page.getByRole("menuitem", { name: title, exact: true }).click();
          }
        }
        await region.waitFor();
        await settled(page);
        // A plugin's window may still load its module.
        const filled = async () =>
          (await region.innerText()).replace(title, "").trim() !== "" || (await region.getByRole("button").count()) > 1;
        for (let i = 0; i < 100 && !(await filled()); i += 1) await page.waitForTimeout(100);
        assert.ok(await filled(), `${title} is empty`);
        await button.click();
        await region.waitFor({ state: "detached" });
      }
    }
  } finally {
    await app.close();
  }
});

test("every settings page opens", async () => {
  const app = await open({ "notes.txt": "one\n" });
  const { page } = app;
  try {
    await choose(page, "File", "Settings…");
    const dialog = page.getByRole("dialog", { name: "Settings" });
    const pages = dialog.getByRole("navigation").getByRole("button");
    await pages.first().waitFor();
    let before = "";
    for (const entry of await pages.all()) {
      await entry.click();
      await settled(page);
      const shown = await dialog.innerText();
      assert.notEqual(shown, before, `${await entry.innerText()} shows the page before it`);
      before = shown;
    }
  } finally {
    await app.close();
  }
});

test("a dialog fits the smallest window, its buttons included", async () => {
  const app = await open({ "notes.txt": "one\n" });
  const { page } = app;
  try {
    const height = 480;
    await page.getByRole("navigation", { name: "Right tool windows" }).getByRole("button", { name: "AI Agent", exact: true }).click();
    await page.getByRole("button", { name: "MCP servers" }).click();
    const dialog = page.getByRole("dialog", { name: "MCP servers" });
    await dialog.waitFor();
    // The welcome window's smallest size.
    await page.setViewportSize({ width: 720, height });
    await settled(page);
    for (const [what, part] of [
      ["the dialog", dialog],
      ["its button", dialog.getByRole("button", { name: "Connect all" })],
    ] as const) {
      const box = await part.boundingBox();
      assert.ok(box && box.y >= 0 && box.y + box.height <= height, `${what} is cut off: ${JSON.stringify(box)}`);
    }
  } finally {
    await app.close();
  }
});

test("a setting is found by its words and changed where it is found", async () => {
  const app = await open({ "a.txt": "a\n" });
  const { page } = app;
  try {
    await choose(page, "File", "Settings…");
    const settings = page.getByRole("dialog", { name: "Settings" });
    await settings.getByLabel("Search settings").fill("wrap long");
    const wrap = settings.getByRole("switch");
    await wrap.waitFor();
    assert.equal(await wrap.count(), 1);
    await wrap.click();
    await settings.getByLabel("Changed from the default").waitFor();
    await settings.getByLabel("Search settings").fill("no such thing");
    await settings.getByText("No settings match").waitFor();
    await settings.getByLabel("Search settings").fill("keymap");
    await settings.getByRole("button", { name: "Keymap", exact: true }).click();
    assert.equal(await settings.getByLabel("Search settings").inputValue(), "");
  } finally {
    await app.close();
  }
});

test("tabs are dragged to another place and beside each other", async () => {
  const app = await open({ "a.txt": "a\n", "b.txt": "one\ntwo\nthree\n", "c.txt": "c\n" });
  const { page } = app;
  try {
    for (const name of ["a.txt", "b.txt", "c.txt"]) await openFile(page, name);
    const groups = page.getByRole("region", { name: "Editor group" });
    const names = async (group: number) => (await groups.nth(group).getByRole("tab").allTextContents()).map((name) => name.trim());
    const becomes = async (...wanted: string[][]) => {
      const now = async () => Promise.all([...Array(await groups.count()).keys()].map(names));
      for (let i = 0; i < 50 && JSON.stringify(await now()) !== JSON.stringify(wanted); i += 1) await page.waitForTimeout(100);
      assert.deepEqual(await now(), wanted);
    };
    const tab = (name: string) => page.getByRole("tab", { name });
    await tab("c.txt").dragTo(tab("a.txt"), { targetPosition: { x: 12, y: 10 } });
    await becomes(["c.txt", "a.txt", "b.txt"]);

    // Typed just before the drag, and dropped near the right side.
    await tab("b.txt").click();
    await page.locator(".cm-line:visible").nth(1).click();
    await page.keyboard.press("End");
    await page.keyboard.type("!");
    const box = (await groups.first().boundingBox())!;
    await tab("b.txt").dragTo(groups.first(), { targetPosition: { x: box.width - 20, y: box.height / 2 } });
    await becomes(["c.txt", "a.txt"], ["b.txt"]);
    await groups.nth(1).getByText("two!").waitFor();
    await page.keyboard.type("#");
    await groups.nth(1).getByText("#two!").waitFor();

    // Back in the middle of the first: its group goes away.
    await tab("b.txt").dragTo(groups.first(), { targetPosition: { x: box.width / 4, y: box.height / 2 } });
    await becomes(["c.txt", "a.txt", "b.txt"]);
    await page.locator(".cm-line:visible").getByText("#two!").waitFor();
  } finally {
    await app.close();
  }
});

test("every tool window can be reached in a low window", async () => {
  const app = await open({ "a.txt": "" });
  const { page } = app;
  try {
    await page.setViewportSize({ width: 900, height: 260 });
    const stripe = page.getByRole("navigation", { name: "Left tool windows" });
    const [upper, lower] = [stripe.locator(":scope > div").first(), stripe.locator(":scope > div").last()];
    // The buttons are laid out anew a moment after the window got lower.
    let box = await lower.boundingBox();
    for (let tries = 0, still = 0; tries < 80 && still < 5; tries += 1) {
      await page.waitForTimeout(100);
      const now = await lower.boundingBox();
      still = now && now.y + now.height <= 260 && JSON.stringify(now) === JSON.stringify(box) ? still + 1 : 0;
      box = now;
    }
    assert.ok(box && box.y >= 0 && box.y + box.height <= 260, JSON.stringify(box));
    // The lower buttons scroll, and the upper ones stay where they are.
    const last = lower.getByRole("button").last();
    const above = await upper.boundingBox();
    const hidden = await last.boundingBox();
    assert.ok(hidden && hidden.y >= box.y + box.height, JSON.stringify(hidden));
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    // Turned until it is at its end: the first turn may come before the buttons are laid out.
    const left = () => lower.evaluate((list) => list.scrollHeight - list.clientHeight - list.scrollTop);
    for (let tries = 0; tries < 30 && (await left()) > 1; tries += 1) {
      await page.mouse.wheel(0, 2_000);
      await page.waitForTimeout(100);
    }
    const shown = await last.boundingBox();
    assert.ok(shown && shown.y + shown.height <= box.y + box.height + 1, JSON.stringify(shown));
    assert.deepEqual(await upper.boundingBox(), above);
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: `${process.env.CLICK_SHOTS}/stripe-low.png` });
    // Those that do not fit are in the list, and one opened from there gets its button.
    await stripe.getByRole("button", { name: "More tool windows", exact: true }).click();
    await page.getByRole("menuitem", { name: "Terminal", exact: true }).click();
    await stripe.getByRole("button", { name: "Terminal", exact: true }).waitFor();
    const menu = await page.getByRole("menuitem", { name: "File" }).boundingBox();
    assert.ok(menu && menu.y >= 0, JSON.stringify(menu));
  } finally {
    await app.close();
  }
});

test("a tool window's button is hidden and shown again", async () => {
  const app = await open({ "a.txt": "" });
  const { page } = app;
  try {
    const stripe = page.getByRole("navigation", { name: "Left tool windows" });
    const log = stripe.getByRole("button", { name: "TODO", exact: true });
    await log.click({ button: "right" });
    await page.getByRole("menuitem", { name: "Hide Button" }).click();
    await log.waitFor({ state: "detached" });
    // The upper and the lower buttons stay apart.
    const boxes = await Promise.all((await stripe.locator(":scope > div").all()).map((part) => part.boundingBox()));
    assert.ok(boxes[0] && boxes[1] && boxes[1].y - (boxes[0].y + boxes[0].height) >= 24, JSON.stringify(boxes));
    await stripe.getByRole("button", { name: "More tool windows", exact: true }).click();
    await page.getByRole("menuitem", { name: "Choose Buttons…" }).click();
    await page.getByRole("dialog").getByRole("checkbox", { name: "TODO", exact: true }).click();
    await page.getByRole("dialog").getByRole("button", { name: "Close", exact: true }).click();
    await log.waitFor();
  } finally {
    await app.close();
  }
});
