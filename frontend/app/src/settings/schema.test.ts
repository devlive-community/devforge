import assert from "node:assert/strict";
import { test } from "node:test";

import { controlFor, parseText, textOf, withChoice, withRole, extensionsOf, templateProblem, templatesOf, contextSizesOf, tokensOf, fileTemplateProblem, fileTemplatesIn, fileTemplatesOf, withFileTemplate } from "./schema.ts";

test("picks a control for each kind of setting", () => {
  assert.deepEqual(controlFor({ type: "boolean" }), { kind: "switch" });
  assert.deepEqual(controlFor({ type: "string", enum: ["a", "b"], "x-enumTitles": ["t.a"] }), {
    kind: "select",
    options: [
      { value: "a", title: "t.a" },
      { value: "b", title: null },
    ],
  });
  assert.deepEqual(controlFor({ type: "integer", minimum: 1, maximum: 9 }), { kind: "number", integer: true, minimum: 1, maximum: 9 });
  assert.deepEqual(controlFor({ type: ["number", "null"] }), { kind: "number", integer: false, minimum: null, maximum: null });
  assert.deepEqual(controlFor({ type: "string" }), { kind: "text" });
  assert.deepEqual(controlFor({ type: "array", items: { type: "string" } }), { kind: "list" });
  assert.deepEqual(controlFor({ type: "object" }), { kind: "json" });
  assert.deepEqual(controlFor({ type: ["string", "number"] }), { kind: "json" });
});

test("turns typed text into values", () => {
  const integer = controlFor({ type: "integer" });
  assert.equal(parseText(integer, " 14 "), 14);
  assert.equal(parseText(integer, "1.5"), undefined);
  assert.equal(parseText(integer, "abc"), undefined);
  assert.equal(parseText(controlFor({ type: "number" }), "1.5"), 1.5);
  const list = controlFor({ type: "array", items: { type: "string" } });
  assert.deepEqual(parseText(list, "a\n\n b \n"), ["a", "b"]);
  assert.equal(textOf(list, ["a", "b"]), "a\nb");
  const json = controlFor({ type: "object" });
  assert.deepEqual(parseText(json, '{"x": 1}'), { x: 1 });
  assert.equal(parseText(json, "{"), undefined);
  assert.equal(textOf(controlFor({ type: "string" }), null), "");
});

test("offers the theme picker where the schema asks for it", () => {
  assert.deepEqual(controlFor({ type: "string", "x-control": "theme" }), { kind: "theme" });
  assert.deepEqual(controlFor({ type: "string", "x-control": "keymap" }), { kind: "keymap" });
  assert.deepEqual(controlFor({ type: "string", "x-control": "language" }), { kind: "language" });
  assert.deepEqual(controlFor({ type: "string", "x-control": "networkCheck" }), { kind: "networkCheck" });
});

test("sets and clears a capability route", () => {
  assert.deepEqual(controlFor({ type: "object", "x-control": "capabilityRoutes" }), { kind: "capabilityRoutes" });
  assert.deepEqual(controlFor({ type: "boolean", "x-control": "telemetryUsage" }), { kind: "telemetryUsage" });
  assert.deepEqual(controlFor({ type: "string", enum: ["stable", "beta"], "x-enumTitles": ["s"], "x-control": "updateChannel" }), {
    kind: "updateChannel",
    options: [
      { value: "stable", title: "s" },
      { value: "beta", title: null },
    ],
  });
  const one = withChoice({}, "java", "completion", "a/b");
  assert.deepEqual(one, { java: { completion: "a/b" } });
  assert.deepEqual(withChoice(one, "java", "hover", "off"), { java: { completion: "a/b", hover: "off" } });
  assert.deepEqual(withChoice(one, "java", "completion", "auto"), {});
  assert.deepEqual(withChoice(null, "xml", "hover", "auto"), {});
});

test("sets and clears an AI role", () => {
  assert.deepEqual(controlFor({ type: "object", "x-control": "aiRoles" }), { kind: "aiRoles" });
  const chat = withRole({ junk: 1 }, "chat", { provider: "p", model: "m", effort: "low" });
  assert.deepEqual(chat, { chat: { provider: "p", model: "m", effort: "low" } });
  assert.deepEqual(withRole(chat, "edit", { provider: "p", model: "n", effort: "" }), {
    chat: { provider: "p", model: "m", effort: "low" },
    edit: { provider: "p", model: "n" },
  });
  assert.deepEqual(withRole(chat, "chat", null), {});
});

test("reads how much a model takes in", () => {
  assert.deepEqual(controlFor({ type: "object", "x-control": "contextSizes" }), { kind: "contextSizes" });
  assert.deepEqual(contextSizesOf({ "p m": 32000, "p n": "x" }), { "p m": 32000 });
  assert.deepEqual(["200k", "1M", "64,000", "12k", "many", ""].map(tokensOf), [200_000, 1_000_000, 64_000, null, null, null]);
});

test("reads and checks the user's live templates", () => {
  assert.deepEqual(controlFor({ type: "array", "x-control": "liveTemplates" }), { kind: "liveTemplates" });
  assert.deepEqual(controlFor({ type: "array", "x-control": "agentHooks" }), { kind: "agentHooks" });
  assert.deepEqual(extensionsOf(" .java, kt;*.xml .java ."), [".java", ".kt", ".xml"]);
  const log = { abbreviation: "log", body: "log.info($MESSAGE$);$END$", extensions: [".java"] };
  assert.deepEqual(templatesOf([log, { abbreviation: 1 }, null]), [log]);
  assert.equal(templateProblem(log, []), null);
  assert.equal(templateProblem({ ...log, body: "a $$ b" }, []), null);
  assert.equal(templateProblem({ ...log, abbreviation: "a b" }, []), "abbreviation");
  assert.equal(templateProblem(log, [log]), "duplicate");
  assert.equal(templateProblem({ ...log, extensions: [".kt"] }, [log]), null);
  assert.equal(templateProblem({ ...log, extensions: [] }, []), "extensions");
  assert.equal(templateProblem({ ...log, body: " " }, []), "body");
  for (const body of ["cost $5", "$A B$"]) assert.equal(templateProblem({ ...log, body }, []), "fields");
});

test("the user's own kinds of files name a file, once with what is asked for", () => {
  const problem = (title: string, file: string) => fileTemplateProblem({ title, file, body: "" });
  assert.equal(problem("Page", "$NAME$.page.ts"), null);
  assert.equal(problem("Docker", "Dockerfile.dev"), null);
  assert.equal(problem(" ", "a.txt"), "title");
  for (const file of ["", "a/b.txt", "..", "$OTHER$.txt", "$NAME$$NAME$"]) assert.equal(problem("x", file), "file", file);
  assert.deepEqual(fileTemplatesOf([{ title: "a", file: "b", body: "c" }, { title: "a" }, 1]), [{ title: "a", file: "b", body: "c" }]);
});

test("keeps only what the user changes of a plugin's kinds of files", () => {
  const builtIn = [
    { id: "a", title: "t.a", file: "a", body: "1" },
    { id: "b", title: "t.b", file: "b", body: "2" },
  ];
  const own = { title: "Own", file: "c", body: "3" };
  assert.deepEqual(fileTemplatesIn(builtIn, "odd"), builtIn);
  const added = withFileTemplate(builtIn, [], 2, own);
  assert.deepEqual(added, [own]);
  const changed = withFileTemplate(builtIn, added, 1, { title: "t.b", file: "b", body: "9" });
  assert.deepEqual(changed, [own, { id: "b", title: "t.b", file: "b", body: "9" }]);
  assert.deepEqual(fileTemplatesIn(builtIn, changed), [builtIn[0], { id: "b", title: "t.b", file: "b", body: "9" }, own]);
  // As it came again: nothing is kept.
  assert.deepEqual(withFileTemplate(builtIn, changed, 1, { title: "t.b", file: "b", body: "2" }), [own]);
  const without = withFileTemplate(builtIn, changed, 0, null);
  assert.deepEqual(fileTemplatesIn(builtIn, without).map((one) => one.title), ["t.b", "Own"]);
  assert.deepEqual(fileTemplatesIn(builtIn, withFileTemplate(builtIn, without, 1, null)).map((one) => one.title), ["t.b"]);
  // One the plugin brings later is there; a change of one it no longer has does nothing.
  const later = [...builtIn, { id: "z", title: "t.z", file: "z", body: "" }];
  assert.deepEqual(fileTemplatesIn(later, without).map((one) => one.title), ["t.b", "t.z", "Own"]);
  assert.deepEqual(fileTemplatesIn([], without), [own]);
});
