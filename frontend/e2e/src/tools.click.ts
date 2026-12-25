// The Developer Tools window: a record made from JSON, a regular expression and a conversion.
import { test } from "node:test";

import { open } from "./app.ts";

test("JSON becomes a record, an expression is tried and a time converted", async () => {
  const app = await open({ "a.txt": "a\n" });
  const { page } = app;
  const patient = { timeout: 30_000 };
  try {
    await page.getByRole("button", { name: "Developer Tools" }).first().click();
    await page.getByRole("combobox", { name: "Kind of code" }).click();
    await page.getByRole("option", { name: "Java record" }).click();
    const json = page.getByRole("textbox", { name: "JSON", exact: true });
    await json.fill('{"items": [');
    await page.getByRole("alert").getByText("line 1").waitFor(patient);
    await json.fill('{"items": [{"sku": "x"}]}');
    await page.getByText("public record Item(").waitFor(patient);

    await page.getByRole("tab", { name: "Regular Expression" }).click();
    await page.getByRole("textbox", { name: "Regular expression" }).fill("(?<user>\\w+)@(\\w+)");
    await page.getByRole("textbox", { name: "Text to try it on" }).fill("ann@home and bo@work");
    await page.getByText("2 matches").waitFor(patient);
    await page.getByRole("checkbox", { name: "Replace" }).click();
    await page.getByRole("textbox", { name: "Replacement, such as $1" }).fill("$2:${user}");
    await page.getByText("home:ann and work:bo").waitFor(patient);
    await page.getByRole("cell", { name: "1 · user" }).waitFor();

    await page.getByRole("tab", { name: "Convert" }).click();
    await page.getByRole("combobox", { name: "Conversion" }).click();
    await page.getByRole("option", { name: "Time" }).click();
    await page.getByRole("textbox", { name: "A timestamp or a date" }).fill("1700000000");
    // Twice where the computer is on that time itself.
    await page.getByText("2023-11-14 22:13:20 +00:00").first().waitFor(patient);
  } finally {
    await app.close();
  }
});
