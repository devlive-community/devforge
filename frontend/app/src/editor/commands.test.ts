import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const read = (path: string) => readFileSync(new URL(path, import.meta.url), "utf8");

test("every editor command the core sends is carried out by the page", () => {
  const menus = read("../../../../crates/app/devforge-desktop/src/menus.rs");
  const table = /const EDITOR_COMMANDS[^=]*= \[([\s\S]*?)\n\];/.exec(menus)?.[1] ?? "";
  const sent = [...table.matchAll(/"platform\.editor\.[A-Za-z]+",\s*"([A-Za-z]+)"/g)].map((match) => match[1]);
  assert.ok(sent.length > 40, "the core's table is read");

  const window = read("./store.ts");
  const editor = read("./EditorPane.tsx") + read("../../../editor/src/editor.ts");
  // What the window does not do itself goes to the active editor, whatever its name.
  assert.match(window, /typeof command === "string"\) \{[^}]*activeCommands\(\);[\s\S]{0,200}editor\.run\(command\)/);
  const handled = (source: string, command: string) =>
    source.includes(`command === "${command}"`) || new RegExp(`^\\s+${command}: `, "m").test(source);
  // Those for whole lines are a table of their own, by name.
  const lines = /const COMMANDS[\s\S]*? = \{([\s\S]*?)\n\};/.exec(read("../../../editor/src/lines.ts"))?.[1] ?? "";
  const named = (command: string) => new RegExp(`^  ${command}[,:]`, "m").test(lines);
  const dropped = sent.filter((command) => command && !handled(window, command) && !handled(editor, command) && !named(command));
  assert.deepEqual(dropped, []);
});
