// C# files completed from the project and .NET, and a project run from the mark beside its code,
// with the .NET SDK installed on the computer. Its test packages may not be there: what
// `dotnet test` does is done by a stand-in, which writes the result the real one writes.
import { execFileSync } from "node:child_process";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

import type { Page } from "playwright-core";

import { choose, open } from "./app.ts";

const PROJECT = `<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup>
    <OutputType>Exe</OutputType>
    <TargetFramework>net9.0</TargetFramework>
    <ImplicitUsings>enable</ImplicitUsings>
  </PropertyGroup>
</Project>
`;
const FILES = {
  "Shop.csproj": PROJECT,
  "Program.cs": `using Shop.Models;

var orders = new List<Order> { new(21), new(2) };
Console.WriteLine($"total {orders.Where(order => order.Price > 3).First().Total(2)}");
`,
  "Models/Order.cs": `namespace Shop.Models;

public class Order(int price)
{
    public int Price { get; } = price;

    /// <summary>What so many cost.</summary>
    public int Total(int count) => Price * count;
}
`,
};
const patient = { timeout: 90_000 };

const dotnet = (() => {
  try {
    const sdks = execFileSync("dotnet", ["--list-sdks"], { encoding: "utf8" });
    return /^9\./m.test(sdks) ? false : "the .NET 9 SDK is not installed";
  } catch {
    return "the .NET SDK is not installed";
  }
})();

async function show(page: Page, name: string): Promise<void> {
  await choose(page, "Navigate", "File…");
  await page.getByRole("dialog").getByRole("textbox").fill(name);
  await page.getByRole("dialog").getByText(name).first().waitFor();
  await page.keyboard.press("Enter");
}

test("a C# file completes from the project and .NET, and its project runs", { skip: dotnet }, async () => {
  const app = await open(FILES);
  const { page } = app;
  try {
    await show(page, "Program.cs");
    await page.locator(".cm-df-runPlace:visible").first().waitFor(patient);
    await page.locator(".cm-df-runPlace:visible").first().click();
    await page.getByRole("menuitem", { name: /^Run “Shop”$/ }).click();
    await page.getByText("total 42").first().waitFor(patient);

    const line = page.locator(".cm-line:visible", { hasText: "WriteLine" });
    await line.click();
    await page.keyboard.press("ControlOrMeta+End");
    const list = page.locator(".cm-tooltip-autocomplete");
    await page.keyboard.type("orders.FirstOrDefault().Tot");
    await list.getByText("Total").first().waitFor(patient);
    await page.keyboard.press("Escape");
    await page.keyboard.type("al(1).ToStr");
    await list.getByText("ToString").first().waitFor(patient);
    await page.keyboard.press("Escape");

    await line.getByText("Total", { exact: true }).click();
    await page.keyboard.press("F12");
    await page.locator(".cm-line:visible", { hasText: "public int Total" }).waitFor(patient);
  } finally {
    await app.close();
  }
});

const TESTS = {
  "Tests.csproj": PROJECT,
  "OrderTests.cs": `namespace Shop.Tests;

public class OrderTests
{
    [Fact]
    public void Total() { }

    [Fact]
    public void Differs() { }
}
`,
};
const STAND_IN = `#!/bin/sh
[ "$1" = "test" ] || exit 1
only=""
while [ $# -gt 0 ]; do
  case "$1" in
    --filter) only="$2"; shift;;
    --results-directory) out="$2"; shift;;
  esac
  shift
done
echo "Determining projects to restore..."
one() {
  case "$only" in ""|*OrderTests.|*"$1"*) echo "$2" >> "$out/results";; esac
}
one Total '<UnitTestResult testId="1" testName="Shop.Tests.OrderTests.Total" duration="00:00:00.0020000" outcome="Passed" />'
one Differs '<UnitTestResult testId="2" testName="Shop.Tests.OrderTests.Differs" duration="00:00:00.0010000" outcome="Failed"><Output><ErrorInfo><Message>Expected 5, got 4</Message></ErrorInfo></Output></UnitTestResult>'
{
  echo "<TestRun><Results>"; cat "$out/results"; echo "</Results><TestDefinitions>"
  echo '<UnitTest id="1"><TestMethod className="Shop.Tests.OrderTests" name="Total" /></UnitTest>'
  echo '<UnitTest id="2"><TestMethod className="Shop.Tests.OrderTests" name="Differs" /></UnitTest>'
  echo "</TestDefinitions></TestRun>"
} > "$out/run.trx"
`;

const windows = process.platform === "win32" ? "the stand-in is a shell script" : false;

test("tests show as a tree, and failed ones run again", { skip: windows }, async () => {
  const programs = mkdtempSync(join(tmpdir(), "devforge-dotnet-"));
  writeFileSync(join(programs, "dotnet"), STAND_IN, { mode: 0o755 });
  const app = await open(TESTS, { programs });
  const { page } = app;
  try {
    await show(page, "OrderTests.cs");
    await page.locator(".cm-df-runPlace:visible").first().click(patient);
    await page.getByRole("menuitem", { name: /^Run “OrderTests”$/ }).click();
    await page.getByText("1 passed, 1 failed, 0 skipped of 2").waitFor(patient);
    await page.getByRole("tree", { name: "Tests" }).getByRole("treeitem", { name: /Differs/ }).click();
    await page.getByText("Expected 5, got 4").first().waitFor();
    await page.getByRole("button", { name: "Run failed tests again" }).click();
    await page.getByText("0 passed, 1 failed, 0 skipped of 1").waitFor(patient);
  } finally {
    await app.close();
  }
});

// A project of tests that needs no package: its own small adapter, and what the SDK has of the
// test platform. `dotnet test` and the process of the tests are the real ones.
const TINY = {
  "Tiny.csproj": `<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup>
    <TargetFramework>net9.0</TargetFramework>
    <AssemblyName>Tiny.TestAdapter</AssemblyName>
    <IsTestProject>true</IsTestProject>
    <ImplicitUsings>enable</ImplicitUsings>
    <Nullable>enable</Nullable>
    <Tools>$(NetCoreTargetingPackRoot)/../sdk/$(NETCoreSdkVersion)</Tools>
  </PropertyGroup>
  <ItemGroup>
    <Reference Include="$(Tools)/Microsoft.VisualStudio.TestPlatform.ObjectModel.dll" />
    <Reference Include="$(Tools)/Microsoft.VisualStudio.TestPlatform.Common.dll" />
    <Reference Include="$(Tools)/Microsoft.TestPlatform.CoreUtilities.dll" />
    <Reference Include="$(Tools)/Microsoft.TestPlatform.CrossPlatEngine.dll" />
    <Reference Include="$(Tools)/Microsoft.TestPlatform.CommunicationUtilities.dll" />
    <Reference Include="$(Tools)/Microsoft.TestPlatform.PlatformAbstractions.dll" />
    <Reference Include="$(Tools)/Microsoft.TestPlatform.Utilities.dll" />
    <Reference Include="$(Tools)/Newtonsoft.Json.dll" />
    <None Include="$(Tools)/testhost-latest.runtimeconfig.json" Link="testhost.runtimeconfig.json" CopyToOutputDirectory="PreserveNewest" Visible="false" />
    <None Include="$(Tools)/testhost.dll" CopyToOutputDirectory="PreserveNewest" Visible="false" />
  </ItemGroup>
</Project>
`,
  "Runner.cs": `using System.Reflection;
using Microsoft.VisualStudio.TestPlatform.ObjectModel;
using Microsoft.VisualStudio.TestPlatform.ObjectModel.Adapter;
using Microsoft.VisualStudio.TestPlatform.ObjectModel.Client;
using Microsoft.VisualStudio.TestPlatform.ObjectModel.Logging;

namespace Tiny;

public class FactAttribute : Attribute { }

[FileExtension(".dll")]
[DefaultExecutorUri("executor://tiny")]
[ExtensionUri("executor://tiny")]
public class Runner : ITestDiscoverer, ITestExecutor
{
    static IEnumerable<(TestCase, MethodInfo)> All(string source) =>
        from type in Assembly.LoadFrom(source).GetTypes()
        from method in type.GetMethods()
        where method.GetCustomAttribute<FactAttribute>() != null
        select (new TestCase($"{type.FullName}.{method.Name}", new Uri("executor://tiny"), source), method);

    public void DiscoverTests(IEnumerable<string> sources, IDiscoveryContext c, IMessageLogger l, ITestCaseDiscoverySink sink)
    {
        foreach (var source in sources) foreach (var (test, _) in All(source)) sink.SendTestCase(test);
    }
    public void RunTests(IEnumerable<TestCase>? tests, IRunContext? c, IFrameworkHandle? h) =>
        RunTests(tests!.Select(t => t.Source).Distinct(), c, h);
    public void RunTests(IEnumerable<string>? sources, IRunContext? c, IFrameworkHandle? h)
    {
        var filter = c!.GetTestCaseFilter(new[] { "FullyQualifiedName" }, _ => TestProperty.Find("TestCase.FullyQualifiedName")!);
        foreach (var source in sources!) foreach (var (test, method) in All(source))
        {
            if (filter != null && !filter.MatchTestCase(test, _ => test.FullyQualifiedName)) continue;
            var result = new TestResult(test) { Outcome = TestOutcome.Passed };
            try { method.Invoke(Activator.CreateInstance(method.DeclaringType!), null); }
            catch (TargetInvocationException e) { result.Outcome = TestOutcome.Failed; result.ErrorMessage = e.InnerException!.Message; result.ErrorStackTrace = e.InnerException.StackTrace; }
            h!.RecordResult(result);
        }
    }
    public void Cancel() { }
}
`,
  "OrderTest.cs": `using Tiny;

namespace Shop;

public class OrderTest
{
    [Fact]
    public void Adds()
    {
        var sum = 20 + 1;
        Console.WriteLine($"sum {sum}");
    }

    [Fact]
    public void Fails()
    {
        throw new InvalidOperationException("no");
    }
}
`,
};

async function stopAt(page: Page, text: string): Promise<void> {
  const line = await page.locator(".cm-line:visible", { hasText: text }).boundingBox();
  const gutter = await page.locator(".cm-df-breakpoints:visible").boundingBox();
  if (!line || !gutter) throw new Error("the line has no place");
  await page.mouse.click(gutter.x + gutter.width / 2, line.y + line.height / 2);
  await page.locator(".cm-df-breakpoint").first().waitFor();
}

test("a C# program is debugged once the user agrees to download the debugger", { skip: dotnet }, async () => {
  const app = await open(FILES, { settings: { "network.downloads": "ask" } });
  const { page } = app;
  try {
    await show(page, "Order.cs");
    await page.locator(".cm-line:visible", { hasText: "Price * count" }).waitFor(patient);
    await stopAt(page, "Price * count");
    await show(page, "Program.cs");
    await page.locator(".cm-df-runPlace:visible").first().click(patient);
    await page.getByRole("menuitem", { name: /^Debug “Shop”$/ }).click();
    const question = page.getByRole("dialog", { name: "Download a component?" });
    await question.getByText("netcoredbg").first().waitFor(patient);
    await question.getByRole("button", { name: "Download" }).click();
    const variables = page.getByRole("list", { name: "Variables", exact: true });
    await variables.getByText("count", { exact: true }).waitFor(patient);
    await page.getByText("Program.<Main>$()").first().click();
    await variables.getByText("orders", { exact: true }).waitFor(patient);
    await page.getByRole("button", { name: /^Resume/ }).first().click();
    await variables.waitFor({ state: "detached", ...patient });
    await page.getByRole("button", { name: "Run", exact: true }).last().click();
    await page.getByText("total 42").first().waitFor(patient);
  } finally {
    await app.close();
  }
});

test("a C# test is debugged", { skip: dotnet }, async () => {
  const app = await open(TINY);
  const { page } = app;
  try {
    await show(page, "OrderTest.cs");
    await page.locator(".cm-line:visible", { hasText: "sum {sum}" }).waitFor(patient);
    await stopAt(page, "sum {sum}");
    await page.locator(".cm-df-runPlace:visible").nth(1).click(patient);
    await page.getByRole("menuitem", { name: /^Debug “Adds”$/ }).click();
    const variables = page.getByRole("list", { name: "Variables", exact: true });
    await variables.getByText("sum", { exact: true }).waitFor(patient);
    await page.getByRole("button", { name: /^Resume/ }).first().click();
    await page.getByRole("button", { name: "Run", exact: true }).last().click();
    await page.getByText("1 passed, 0 failed, 0 skipped of 1").waitFor(patient);
  } finally {
    await app.close();
  }
});
