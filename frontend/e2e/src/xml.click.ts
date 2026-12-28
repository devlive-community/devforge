// XML by its schema: a document is checked and completed by an XSD of the project and leads there.
import { test } from "node:test";

import { open, openFile } from "./app.ts";

const patient = { timeout: 60_000 };

test("a document is completed and checked by the schema of the project", async () => {
  const app = await open({
    "job.xml":
      '<job xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" xsi:noNamespaceSchemaLocation="job.xsd" kind="odd">\n\n</job>\n',
    "job.xsd":
      '<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">\n  <xs:element name="job">\n    <xs:complexType>\n      <xs:sequence>\n        <xs:element name="step" type="xs:string"/>\n      </xs:sequence>\n      <xs:attribute name="kind" type="Kind"/>\n    </xs:complexType>\n  </xs:element>\n  <xs:simpleType name="Kind">\n    <xs:restriction base="xs:string">\n      <xs:enumeration value="fast"/>\n    </xs:restriction>\n  </xs:simpleType>\n</xs:schema>\n',
  });
  const { page } = app;
  try {
    await openFile(page, "job.xml", 2);
    const editor = page.locator(".cm-content").first();
    await editor.locator(".cm-lintRange-error", { hasText: "odd" }).waitFor(patient);
    await page.keyboard.type("  <");
    await page.getByRole("option", { name: /step/ }).first().click(patient);
    await editor.locator(".cm-line", { hasText: "<step></step>" }).waitFor(patient);
    await page.keyboard.type("go");
    const step = editor.locator(".cm-line", { hasText: "<step>go</step>" }).locator(".cm-df-hl-keyword");
    await step.first().waitFor(patient);
    await editor.locator(".cm-lintRange-error", { hasText: "odd" }).waitFor(patient);
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: `${process.env.CLICK_SHOTS}/xml-schema.png` });
    await step.nth(1).click({ modifiers: ["ControlOrMeta"] });
    await page.getByRole("tab", { name: "job.xsd" }).waitFor(patient);
  } finally {
    await app.close();
  }
});
