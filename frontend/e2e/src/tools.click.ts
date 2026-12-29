// The Developer Tools window: a record made from JSON, a regular expression, a conversion, a cron
// expression and a token.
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

test("a cron expression tells its next runs, and a token what is in it", async () => {
  const app = await open({ "a.txt": "a\n" });
  const { page } = app;
  const patient = { timeout: 30_000 };
  const shot = async (name: string) => {
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: `${process.env.CLICK_SHOTS}/${name}.png` });
  };
  try {
    await page.getByRole("button", { name: "Developer Tools" }).first().click();
    await page.getByRole("tab", { name: "Cron" }).click();
    const cron = page.getByRole("textbox", { name: "Cron expression" });
    await cron.fill("0 0/30 9 * *");
    await page.getByRole("alert").getByText("Field 2 cannot be 0/30").waitFor(patient);
    await cron.fill("30 8 13 * FRI");
    await page.getByText("either the day of the month or the day of the week").waitFor(patient);
    await page.getByRole("table", { name: /^Next runs/ }).getByText(/ 08:30:00$/).first().waitFor();
    await page.getByRole("combobox", { name: "Kind of cron expression" }).click();
    await page.getByRole("option", { name: /^Quartz/ }).click();
    await cron.fill("0 0 9 ? * 2-6");
    await page.getByRole("cell", { name: "Mon, Tue, Wed, Thu, Fri" }).waitFor(patient);
    await shot("cron");

    await page.getByRole("tab", { name: "JWT" }).click();
    const part = (value: object) => Buffer.from(JSON.stringify(value)).toString("base64url");
    const token = page.getByRole("textbox", { name: "JSON Web Token" });
    await token.fill("abc");
    await page.getByRole("alert").getByText("This is not a JSON Web Token").waitFor(patient);
    await token.fill(`Bearer ${part({ alg: "HS256" })}.${part({ sub: "ann", iat: 1_600_000_000, exp: 1_700_000_000 })}.${part({})}`);
    await page.getByText("Expired", { exact: true }).waitFor(patient);
    await page.getByText('"sub": "ann"').waitFor();
    await shot("jwt");
  } finally {
    await app.close();
  }
});
