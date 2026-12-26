// GraphQL files: a query is checked and completed by the schema of another file and leads there.
import { test } from "node:test";

import { open, openFile } from "./app.ts";

const patient = { timeout: 60_000 };

test("a query is completed and checked by the schema of the project", async () => {
  const app = await open({
    "user.graphql": "query User($id: ID!) {\n  user(id: $id) {\n    nam\n\n  }\n}\n",
    "schema.graphql":
      'type Query {\n  user(id: ID!): User\n}\n\n"Somebody."\ntype User {\n  id: ID!\n  name: String\n  role: Role\n}\n\nenum Role {\n  ADMIN\n}\n',
  });
  const { page } = app;
  try {
    await openFile(page, "user.graphql", 4);
    const editor = page.locator(".cm-content").first();
    await editor.locator(".cm-df-hl-type", { hasText: "ID" }).waitFor(patient);
    await editor.locator(".cm-lintRange-error", { hasText: "nam" }).waitFor(patient);
    await page.keyboard.type("    ro");
    await page.getByRole("option", { name: /role/ }).first().click(patient);
    const role = editor.locator(".cm-line", { hasText: "role" }).locator(".cm-df-hl-property");
    await role.waitFor(patient);
    await role.click({ modifiers: ["ControlOrMeta"] });
    await page.getByRole("tab", { name: "schema.graphql" }).waitFor(patient);
  } finally {
    await app.close();
  }
});
