// PHP files completed from the project and from what PHP brings, and programs and tests run from
// the marks beside them, with the PHP installed on the computer. PHPUnit is a stand-in that says
// what the real one says with `--teamcity`.
import { execFileSync } from "node:child_process";
import { test } from "node:test";

import type { Page } from "playwright-core";

import { choose, open } from "./app.ts";

const PHPUNIT = `<?php
$filter = '//';
foreach ($argv as $at => $arg) if ($arg === '--filter') $filter = $argv[$at + 1];
class TestCase { function same($a, $b) { if ($a !== $b) throw new Exception("Failed asserting that $b is $a."); } }
$file = getcwd() . '/tests/OrderTest.php';
require $file;
$place = "php_qn://$file::\\\\OrderTest";
echo "PHPUnit 11.5.2 by a stand-in\\n##teamcity[testSuiteStarted name='OrderTest' locationHint='$place']\\n";
foreach (['testTotal', 'testDiffers'] as $name) {
  if (!preg_match($filter, "OrderTest::$name")) continue;
  echo "##teamcity[testStarted name='$name' locationHint='$place::$name']\\n";
  try { (new OrderTest)->$name(); } catch (Exception $e) {
    echo "##teamcity[testFailed name='$name' message='{$e->getMessage()}' details='$file:12|n']\\n";
  }
  echo "##teamcity[testFinished name='$name' duration='1']\\n";
}
echo "##teamcity[testSuiteFinished name='OrderTest']\\n";
`;

const FILES = {
  "main.php": `<?php
require 'src/Order.php';

use Shop\\Order;

$order = new Order(21);
echo 'total ', $order->total(2), "\\n";

`,
  "src/Order.php": `<?php
namespace Shop;

class Order
{
    public function __construct(private int $price) {}

    /** What so many cost. */
    public function total(int $count): int
    {
        return $this->price * $count;
    }
}
`,
  "broken.php": "<?php\n$a = ;\n",
  "tests/OrderTest.php": `<?php
require_once 'src/Order.php';

class OrderTest extends TestCase
{
    public function testTotal(): void
    {
        $this->same(42, (new Shop\\Order(21))->total(2));
    }

    public function testDiffers(): void
    {
        $this->same(5, 4);
    }
}
`,
  "vendor/bin/phpunit": PHPUNIT,
};
const patient = { timeout: 60_000 };

const php = (() => {
  try {
    execFileSync("php", ["-v"], { stdio: "ignore" });
    return false;
  } catch {
    return "PHP is not installed";
  }
})();

async function show(page: Page, name: string): Promise<void> {
  await choose(page, "Navigate", "File…");
  await page.getByRole("dialog").getByRole("textbox").fill(name);
  await page.getByRole("dialog").getByText(name).first().waitFor();
  await page.keyboard.press("Enter");
}

test("a PHP file completes, leads to what it uses, and shows what PHP finds wrong", { skip: php }, async () => {
  const app = await open(FILES);
  const { page } = app;
  try {
    await show(page, "broken.php");
    await page.locator(".cm-lintRange-error:visible").first().waitFor(patient);

    await show(page, "main.php");
    await page.locator(".cm-df-runPlace:visible").first().waitFor(patient);
    const list = page.locator(".cm-tooltip-autocomplete");
    await page.locator(".cm-line:visible", { hasText: "echo" }).getByText("total", { exact: true }).click(patient);
    await page.keyboard.press("F12");
    await page.locator(".cm-line:visible", { hasText: "public function total" }).waitFor(patient);

    await show(page, "main.php");
    await page.locator(".cm-line:visible", { hasText: "echo" }).click();
    await page.keyboard.press("ControlOrMeta+End");
    await page.keyboard.type("$order->to");
    await list.getByText("total").first().waitFor(patient);
    await list.getByText("total").first().click();
    await page.keyboard.type("strle");
    await list.getByText("strlen").first().waitFor(patient);
    await page.keyboard.press("Escape");
  } finally {
    await app.close();
  }
});

test("a PHP file runs, and tests show as a tree", { skip: php }, async () => {
  const app = await open(FILES);
  const { page } = app;
  try {
    await show(page, "main.php");
    await page.locator(".cm-df-runPlace:visible").first().click(patient);
    await page.getByRole("menuitem", { name: /^Run “main.php”$/ }).click();
    await page.getByText("total 42").first().waitFor(patient);

    await show(page, "OrderTest.php");
    await page.locator(".cm-line:visible", { hasText: "class OrderTest" }).waitFor();
    await page.locator(".cm-df-runPlace:visible").first().click(patient);
    await page.getByRole("menuitem", { name: /^Run “OrderTest”$/ }).click();
    await page.getByText("1 passed, 1 failed, 0 skipped of 2").waitFor(patient);
    await page.getByRole("tree", { name: "Tests" }).getByRole("treeitem", { name: /testDiffers/ }).click();
    await page.getByText("Failed asserting that 4 is 5.").first().waitFor();
    await page.getByRole("button", { name: "Run failed tests again" }).click();
    await page.getByText("0 passed, 1 failed, 0 skipped of 1").waitFor(patient);
  } finally {
    await app.close();
  }
});

// Xdebug is built for one version of PHP, so it is not brought: the one PHP has is used, or the
// file DEVFORGE_TEST_XDEBUG names.
const ownXdebug = process.env.DEVFORGE_TEST_XDEBUG ?? "";
const hasXdebug = !php && execFileSync("php", ["-m"], { encoding: "utf8" }).includes("Xdebug");
const xdebug = php || (hasXdebug || ownXdebug ? false : "Xdebug is not installed");

async function stopAt(page: Page, text: string): Promise<void> {
  const line = await page.locator(".cm-line:visible", { hasText: text }).boundingBox();
  const gutter = await page.locator(".cm-df-breakpoints:visible").boundingBox();
  if (!line || !gutter) throw new Error("the line has no place");
  await page.mouse.click(gutter.x + gutter.width / 2, line.y + line.height / 2);
  await page.locator(".cm-df-breakpoint").first().waitFor();
}

test("a PHP script and a test are debugged", { skip: xdebug }, async () => {
  const app = await open(FILES, { settings: { "php.xdebug": ownXdebug } });
  const { page } = app;
  try {
    await show(page, "Order.php");
    await page.locator(".cm-line:visible", { hasText: "* $count" }).waitFor(patient);
    await stopAt(page, "* $count");
    await show(page, "main.php");
    await page.locator(".cm-df-runPlace:visible").first().click(patient);
    await page.getByRole("menuitem", { name: /^Debug “main.php”$/ }).click();
    const variables = page.getByRole("list", { name: "Variables", exact: true });
    await variables.getByText("$count", { exact: true }).waitFor(patient);
    await page.getByRole("button", { name: /^Resume/ }).first().click();
    await variables.waitFor({ state: "detached", ...patient });
    await page.getByRole("button", { name: "Run", exact: true }).last().click();
    await page.getByText("total 42").first().waitFor(patient);

    await show(page, "OrderTest.php");
    await page.locator(".cm-line:visible", { hasText: "class OrderTest" }).waitFor();
    await page.locator(".cm-df-runPlace:visible").first().click(patient);
    await page.getByRole("menuitem", { name: /^Debug “OrderTest”$/ }).click();
    await variables.getByText("$count", { exact: true }).waitFor(patient);
    await page.getByRole("button", { name: /^Resume/ }).first().click();
    await page.getByRole("button", { name: "Run", exact: true }).last().click();
    await page.getByText("1 passed, 1 failed, 0 skipped of 2").waitFor(patient);
  } finally {
    await app.close();
  }
});

test("debugging PHP without Xdebug says how to get it", { skip: php || hasXdebug }, async () => {
  const app = await open(FILES);
  const { page } = app;
  try {
    await show(page, "main.php");
    await page.locator(".cm-df-runPlace:visible").first().click(patient);
    await page.getByRole("menuitem", { name: /^Debug “main.php”$/ }).click();
    await page.getByText(/pecl install xdebug/).first().waitFor(patient);
  } finally {
    await app.close();
  }
});
