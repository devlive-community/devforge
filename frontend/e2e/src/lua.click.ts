// Lua files completed from the project and from what Lua brings, and programs and tests run from
// the marks beside them, with the Lua installed on the computer. busted is a stand-in that calls
// the handler of the plugin as the real one does.
import { execFileSync } from "node:child_process";
import { chmodSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

import type { Page } from "playwright-core";

import { choose, open } from "./app.ts";

const BUSTED = `#!/usr/bin/env lua
local heard, output, filter, file = {}, nil, "", nil
for _, one in ipairs(arg) do
  if one:match("^%-%-output=") then output = one:sub(10)
  elseif one:match("^%-%-filter=") then filter = one:sub(10)
  else file = one end
end
package.preload["busted"] = function()
  return { subscribe = function(what, f) heard[table.concat(what, " ")] = f end }
end
package.preload["busted.outputHandlers.base"] = function() return function() return {} end end
dofile(output)({})
local trace, above = { source = "@" .. file }, ""
function describe(name, f)
  above = name .. " "
  local group = { name = name, descriptor = "describe", trace = trace }
  heard["describe start"](group)
  f()
  heard["describe end"](group)
end
function it(name, f)
  if not (above .. name):find(filter) then return end
  local one = { name = name, descriptor = "it", trace = trace, duration = 0.001 }
  heard["test start"](one)
  local ok, said = pcall(f)
  if not ok then heard["failure"](one, nil, said, { traceback = "" }) end
  heard["test end"](one, nil, ok and "success" or "failure")
end
dofile(file)
`;

const FILES = {
  "main.lua": `local Order = require("shop.order")

local order = Order.new(21)
print("total " .. order:total(2))

`,
  "shop/order.lua": `local Order = {}
Order.__index = Order

function Order.new(price)
  return setmetatable({ price = price }, Order)
end

--- What so many cost.
function Order:total(count)
  return self.price * count
end

return Order
`,
  "broken.lua": "print(1)\na = )\n",
  "lua_modules/bin/busted": BUSTED,
  "spec/order_spec.lua": `describe("Order", function()
  it("adds", function()
    assert(42 == require("shop.order").new(21):total(2))
  end)
  it("differs", function()
    error("Expected 5, but got 4")
  end)
end)
`,
};
const patient = { timeout: 60_000 };

const lua = (() => {
  if (process.platform === "win32") return "The stand-in is a script";
  try {
    execFileSync("lua", ["-v"], { stdio: "ignore" });
    return false;
  } catch {
    return "Lua is not installed";
  }
})();

async function show(page: Page, name: string): Promise<void> {
  await choose(page, "Navigate", "File…");
  await page.getByRole("dialog").getByRole("textbox").fill(name);
  await page.getByRole("dialog").getByText(name).first().waitFor();
  await page.keyboard.press("Enter");
}

test("a Lua file completes, leads to what it uses, and shows what Lua finds wrong", { skip: lua }, async () => {
  const app = await open(FILES);
  const { page } = app;
  try {
    await show(page, "broken.lua");
    await page.locator(".cm-lintRange-error:visible").first().waitFor(patient);

    await show(page, "main.lua");
    await page.locator(".cm-df-runPlace:visible").first().waitFor(patient);
    const list = page.locator(".cm-tooltip-autocomplete");
    await page.locator(".cm-line:visible", { hasText: "print" }).getByText("total", { exact: true }).last().click(patient);
    await page.keyboard.press("F12");
    await page.locator(".cm-line:visible", { hasText: "function Order:total" }).waitFor(patient);

    await show(page, "main.lua");
    await page.locator(".cm-line:visible", { hasText: "print" }).click();
    await page.keyboard.press("ControlOrMeta+End");
    await page.keyboard.type("order:to");
    await list.getByText("total").first().waitFor(patient);
    await list.getByText("total").first().click();
    await page.keyboard.press("ControlOrMeta+End");
    await page.keyboard.press("Enter");
    await page.keyboard.type("string.upp");
    await list.getByText("upper").first().waitFor(patient);
    await page.keyboard.press("Escape");
  } finally {
    await app.close();
  }
});

test("a Lua file runs, and tests show as a tree", { skip: lua }, async () => {
  const app = await open(FILES);
  chmodSync(join(app.project, "lua_modules/bin/busted"), 0o755);
  const { page } = app;
  try {
    await show(page, "main.lua");
    await page.locator(".cm-df-runPlace:visible").first().click(patient);
    await page.getByRole("menuitem", { name: /^Run “main.lua”$/ }).click();
    await page.getByText("total 42").first().waitFor(patient);

    await show(page, "order_spec.lua");
    await page.locator(".cm-line:visible", { hasText: "describe" }).waitFor();
    await page.locator(".cm-df-runPlace:visible").first().click(patient);
    await page.getByRole("menuitem", { name: /^Run “Order”$/ }).click();
    await page.getByText("1 passed, 1 failed, 0 skipped of 2").waitFor(patient);
    await page.getByRole("tree", { name: "Tests" }).getByRole("treeitem", { name: /differs/ }).click();
    await page.getByText("Expected 5, but got 4").first().waitFor();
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

test("a Lua program and a test are debugged", { skip: lua }, async () => {
  const app = await open(FILES);
  chmodSync(join(app.project, "lua_modules/bin/busted"), 0o755);
  const { page } = app;
  try {
    await show(page, "order.lua");
    await page.locator(".cm-line:visible", { hasText: "return self.price" }).waitFor(patient);
    await stopAt(page, "return self.price");
    await show(page, "main.lua");
    await page.locator(".cm-df-runPlace:visible").first().click(patient);
    await page.getByRole("menuitem", { name: /^Debug “main.lua”$/ }).click();
    const variables = page.getByRole("list", { name: "Variables", exact: true });
    await variables.getByText("{price = 21}", { exact: true }).waitFor(patient);
    await page.getByRole("button", { name: "Step Out" }).first().click();
    await variables.getByText("order", { exact: true }).waitFor(patient);
    await page.getByRole("button", { name: /^Resume/ }).first().click();
    await variables.waitFor({ state: "detached", ...patient });
    await page.getByRole("button", { name: "Run", exact: true }).last().click();
    await page.getByText("total 42").first().waitFor(patient);

    await show(page, "order_spec.lua");
    await page.locator(".cm-line:visible", { hasText: "describe" }).waitFor();
    await page.locator(".cm-df-runPlace:visible").nth(1).click(patient);
    await page.getByRole("menuitem", { name: /^Debug “adds”$/ }).click();
    await variables.getByText("{price = 21}", { exact: true }).waitFor(patient);
    await page.getByRole("button", { name: /^Resume/ }).first().click();
    await page.getByRole("button", { name: "Run", exact: true }).last().click();
    await page.getByText("1 passed, 0 failed, 0 skipped of 1").waitFor(patient);
  } finally {
    await app.close();
  }
});
