// Ruby files completed from the project and from what Ruby brings, and programs and Minitest tests
// run from the marks beside them, with the Ruby installed on the computer.
import { execFileSync } from "node:child_process";
import { test } from "node:test";

import type { Page } from "playwright-core";

import { choose, open } from "./app.ts";

const FILES = {
  "main.rb": `require_relative 'lib/order'

order = Shop::Order.new(21)
puts "total #{order.total(2)}"

`,
  "lib/order.rb": `module Shop
  class Order
    def initialize(price)
      @price = price
    end

    # What so many cost.
    def total(count)
      @price * count
    end
  end
end
`,
  "broken.rb": "puts 1\na = )\n",
  "test/order_test.rb": `require 'minitest/autorun'
require 'order'

class OrderTest < Minitest::Test
  def test_total
    assert_equal 42, Shop::Order.new(21).total(2)
  end

  def test_differs
    assert_equal 5, 4
  end
end
`,
};
const patient = { timeout: 60_000 };

const ruby = (() => {
  try {
    execFileSync("ruby", ["-e", "require 'minitest'"], { stdio: "ignore" });
    return false;
  } catch {
    return "Ruby or Minitest is not installed";
  }
})();

async function show(page: Page, name: string): Promise<void> {
  await choose(page, "Navigate", "File…");
  await page.getByRole("dialog").getByRole("textbox").fill(name);
  await page.getByRole("dialog").getByText(name).first().waitFor();
  await page.keyboard.press("Enter");
}

test("a Ruby file completes, leads to what it uses, and shows what Ruby finds wrong", { skip: ruby }, async () => {
  const app = await open(FILES);
  const { page } = app;
  try {
    await show(page, "broken.rb");
    await page.locator(".cm-lintRange-error:visible").first().waitFor(patient);

    await show(page, "main.rb");
    await page.locator(".cm-df-runPlace:visible").first().waitFor(patient);
    const list = page.locator(".cm-tooltip-autocomplete");
    await page.locator(".cm-line:visible", { hasText: "puts" }).getByText("total", { exact: true }).last().click(patient);
    await page.keyboard.press("F12");
    await page.locator(".cm-line:visible", { hasText: "def total" }).waitFor(patient);

    await show(page, "main.rb");
    await page.locator(".cm-line:visible", { hasText: "puts" }).click();
    await page.keyboard.press("ControlOrMeta+End");
    await page.keyboard.type("order.to");
    await list.getByText("total").first().waitFor(patient);
    await list.getByText("total").first().click();
    await page.keyboard.press("Enter");
    await page.keyboard.type("'x'.upca");
    await list.getByText("upcase").first().waitFor(patient);
    await page.keyboard.press("Escape");
  } finally {
    await app.close();
  }
});

test("a Ruby file runs, and tests show as a tree", { skip: ruby }, async () => {
  const app = await open(FILES);
  const { page } = app;
  try {
    await show(page, "main.rb");
    await page.locator(".cm-df-runPlace:visible").first().click(patient);
    await page.getByRole("menuitem", { name: /^Run “main.rb”$/ }).click();
    await page.getByText("total 42").first().waitFor(patient);

    await show(page, "order_test.rb");
    await page.locator(".cm-line:visible", { hasText: "class OrderTest" }).waitFor();
    await page.locator(".cm-df-runPlace:visible").first().click(patient);
    await page.getByRole("menuitem", { name: /^Run “OrderTest”$/ }).click();
    await page.getByText("1 passed, 1 failed, 0 skipped of 2").waitFor(patient);
    await page.getByRole("tree", { name: "Tests" }).getByRole("treeitem", { name: /test_differs/ }).click();
    await page.getByText("Expected: 5").first().waitFor();
    await page.getByRole("button", { name: "Run failed tests again" }).click();
    await page.getByText("0 passed, 1 failed, 0 skipped of 1").waitFor(patient);
  } finally {
    await app.close();
  }
});

async function stopAt(page: Page, text: string): Promise<void> {
  const line = await page.locator(".cm-line:visible", { hasText: text }).boundingBox();
  const gutter = await page.locator(".cm-df-breakpoints:visible").boundingBox();
  if (!line || !gutter) throw new Error("the line has no place");
  await page.mouse.click(gutter.x + gutter.width / 2, line.y + line.height / 2);
  await page.locator(".cm-df-breakpoint").first().waitFor();
}

test("a Ruby program and a test are debugged", { skip: ruby }, async () => {
  const app = await open(FILES);
  const { page } = app;
  try {
    await show(page, "order.rb");
    await page.locator(".cm-line:visible", { hasText: "* count" }).waitFor(patient);
    await stopAt(page, "* count");
    await show(page, "main.rb");
    await page.locator(".cm-df-runPlace:visible").first().click(patient);
    await page.getByRole("menuitem", { name: /^Debug “main.rb”$/ }).click();
    const variables = page.getByRole("list", { name: "Variables", exact: true });
    await variables.getByText("count", { exact: true }).waitFor(patient);
    await page.getByRole("button", { name: "Step Out" }).first().click();
    await variables.getByText("order", { exact: true }).waitFor(patient);
    await page.getByRole("button", { name: /^Resume/ }).first().click();
    await variables.waitFor({ state: "detached", ...patient });
    await page.getByRole("button", { name: "Run", exact: true }).last().click();
    await page.getByText("total 42").first().waitFor(patient);

    await show(page, "order_test.rb");
    await page.locator(".cm-line:visible", { hasText: "class OrderTest" }).waitFor();
    await page.locator(".cm-df-runPlace:visible").nth(1).click(patient);
    await page.getByRole("menuitem", { name: /^Debug “/ }).click();
    await variables.getByText("count", { exact: true }).waitFor(patient);
    await page.getByRole("button", { name: /^Resume/ }).first().click();
    await page.getByRole("button", { name: "Run", exact: true }).last().click();
    await page.getByText("1 passed, 0 failed, 0 skipped of 1").waitFor(patient);
  } finally {
    await app.close();
  }
});
