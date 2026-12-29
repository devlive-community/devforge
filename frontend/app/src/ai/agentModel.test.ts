import assert from "node:assert/strict";
import { test } from "node:test";

import { endedAs,
  callsOf,
  detailOf,
  editOf,
  failedHooks,
  hooksOf,
  isNote,
  interrupted,
  isSummary,
  modeAmong,
  modesListed,
  notRun,
  onlyResults,
  placeOf,
  relativeTo,
  resultsOf,
  summarizing,
  subOf,
  summary,
  slashMatches,
  tasksOf,
  trailOf,
  waitingOf,
  type Step,
} from "./agentModel.ts";

const read = { id: "1", name: "read_file", input: { path: "a.rs" }, risk: "read" as const };
const edit = { id: "2", name: "edit_file", input: { path: "a.rs", oldText: "x", newText: "y" }, risk: "edit" as const };

test("steps fold into calls with what became of them", () => {
  const steps: Step[] = [
    { kind: "call", call: read, decision: "allow" },
    { kind: "result", id: "1", outcome: { content: "text" } },
    { kind: "call", call: edit, decision: "ask" },
  ];
  const calls = callsOf(steps);
  assert.equal(calls.length, 2);
  assert.deepEqual(calls[0]?.outcome, { content: "text" });
  assert.deepEqual(waitingOf(calls).map((c) => c.call.id), ["2"]);
  const answered = callsOf([...steps, { kind: "answered", id: "2", answer: { answer: "deny", reason: "no" } }]);
  assert.deepEqual(waitingOf(answered), []);
});

test("a call that never ran is told from a failed one", () => {
  assert.equal(notRun({ content: "Not run: the user stopped the task.", isError: true }), true);
  assert.equal(notRun({ content: "Error: no such file", isError: true }), false);
  assert.equal(notRun({ content: "Not run: a line of a file" }), false);
  assert.equal(notRun(undefined), false);
  assert.equal(interrupted({ content: "Stopped by the user while it ran. Error: x", isError: true }), true);
  assert.equal(interrupted({ content: "Error: no such file", isError: true }), false);
});

test("calls are summed up by what they act on", () => {
  assert.equal(summary("read_file", { path: "a.rs" }), "a.rs");
  assert.equal(summary("terminal_command", { command: "cargo test" }), "cargo test");
  assert.equal(
    summary("refactor_symbol", { path: "a.rs", symbol: "one", action: "rename", newName: "two" }),
    "rename one → two (a.rs)",
  );
  assert.equal(summary("find_usages", { path: "a.rs", symbol: "one" }), "one (a.rs)");
  assert.equal(summary("run_tests", { path: "ATest.java", test: "adds" }), "ATest.java › adds");
  assert.equal(summary("run_configuration", { name: "App" }), "App");
  assert.equal(summary("view_page", { url: "http://localhost/", steps: [] }), "http://localhost/");
  assert.equal(summary("extract_code", { path: "A.java", code: "1 + 2", into: "variable", name: "sum" }), "variable sum (A.java)");
  assert.equal(summary("fix_problem", { path: "A.java", line: 3, fix: "import:a.B" }), "A.java › import:a.B");
  assert.equal(summary("move_file", { from: "a", to: "b" }), "a → b");
  assert.equal(summary("list_dir", {}), "");
  assert.deepEqual(editOf(edit), { before: "x", after: "y" });
  assert.equal(editOf(read), null);
});

test("results are found by call and result-only messages are told apart", () => {
  const messages = [
    { content: [{ type: "toolResult" as const, toolUseId: "1", content: "ok" }] },
    { content: [{ type: "text" as const, text: "next task" }] },
  ];
  assert.deepEqual(resultsOf(messages).get("1"), { content: "ok", isError: false });
  assert.equal(onlyResults(messages[0]!.content), true);
  assert.equal(onlyResults(messages[1]!.content), false);
});

test("a mode the settings keep off is listed and taken once they allow it", () => {
  const policy = { plugin: "p", title: "t" };
  const modes = (auto: boolean, decided = true) => [
    { mode: "ask" as const, available: true },
    { mode: "edit" as const, available: true },
    { mode: "auto" as const, available: auto, policy: decided ? policy : null },
  ];
  assert.deepEqual(modesListed(modes(false)).map((m) => m.mode), ["ask", "edit", "auto"]);
  assert.deepEqual(modesListed(modes(false, false)).map((m) => m.mode), ["ask", "edit"], "no plugin decides it");
  assert.deepEqual(modesListed(modes(false, false), true).map((m) => m.mode), ["ask", "edit", "auto"], "the one there is cannot work");
  assert.equal(modeAmong(modes(false), "auto", "edit"), "edit");
  assert.equal(modeAmong(modes(true), "auto", "edit"), "auto");
  assert.equal(modeAmong(modes(true), null, "ask"), "ask");
  assert.equal(modeAmong(modes(false), null, "auto"), "edit");
});

test("what a call would do is told in full before it is approved", () => {
  const call = (name: string, input: unknown) => ({ id: "1", name, input, risk: "edit" as const });
  assert.equal(detailOf(call("create_file", { path: "a", text: "one\ntwo\n" })), "one\ntwo\n");
  assert.equal(detailOf(call("terminal_command", { command: "a command" })), null, "its line shows it whole");
  assert.equal(detailOf(call("edit_file", { path: "a", oldText: "x", newText: "y" })), null, "shown as a comparison");
  assert.equal(detailOf(call("plugin_tool", { url: "u" })), "url: u");
  const commit = { message: "fix: it\n\npaths: none\n", paths: ["a", "b"], amend: false };
  assert.equal(detailOf(call("plugin_tool", commit)), "message:\n  fix: it\n  \n  paths: none\npaths:\n  - a\n  - b\namend: false");
  const steps = [{ action: "fill", target: "Name", text: "a\nb" }, { action: "click", target: "Save" }];
  assert.equal(detailOf(call("view_page", { steps })), 'steps:\n  - action: "fill", target: "Name", text: "a\\nb"\n  - action: "click", target: "Save"');
  assert.equal(detailOf(call("plugin_tool", {})), null);
});

test("a run is summarizing until its steps tell how that went", () => {
  assert.equal(summarizing([]), false);
  assert.equal(summarizing([{ kind: "compacting" }]), true);
  assert.equal(summarizing([{ kind: "compacting" }, { kind: "compacted", ok: false }]), false);
  assert.equal(isSummary("The conversation so far was replaced by this summary of it.\n\nx"), true);
  assert.equal(isSummary("Summarize the conversation"), false);
});

test("a call leads to its file, at the text it put there", () => {
  const call = (name: string, input: unknown) => ({ id: "1", name, input, risk: "edit" as const });
  assert.deepEqual(placeOf(call("edit_file", { path: "a", oldText: "x", newText: "y" })), { path: "a", text: "y" });
  assert.deepEqual(placeOf(call("edit_file", { path: "a", oldText: "x", newText: "" })), { path: "a" });
  assert.equal(placeOf(call("delete_file", { path: "a" })), null);
});

test("paths are shown from the project's folder", () => {
  assert.equal(relativeTo("/p", "/p/src/a"), "src/a");
  assert.equal(relativeTo("C:\\p", "C:\\p\\a"), "a");
  assert.equal(relativeTo("/p", "/pq/a"), "/pq/a");
});

test("the last list of steps and what the user added are read from the steps", () => {
  const list = (id: string, status: "active" | "done"): Step[] => [
    { kind: "call", call: { id, name: "update_tasks", input: { tasks: [{ title: "read", status }] }, risk: "read" }, decision: "allow" },
    { kind: "result", id, outcome: { content: "ok" } },
  ];
  const read: Step = { kind: "call", call: { id: "r", name: "read_file", input: { path: "a" }, risk: "read" }, decision: "allow" };
  const steps: Step[] = [...list("1", "active"), { kind: "said", text: "before" }, read, { kind: "said", text: "now" }, ...list("2", "done")];
  assert.deepEqual(tasksOf(steps), [{ title: "read", status: "done" }]);
  assert.deepEqual(tasksOf([read]), []);
  const trail = trailOf(steps, new Set(), new Set(["before"]));
  assert.deepEqual(trail.map((part) => (part.kind === "said" ? part.text : part.state.call.id)), ["r", "now"]);
  assert.deepEqual(trailOf(steps, new Set(["r"]), new Set(["before", "now"])), []);
});

test("a folder's rules that come with results are no task", () => {
  const result = { type: "toolResult" as const, toolUseId: "1", content: "ok" };
  assert.equal(onlyResults([result, { type: "text", text: '<instructions path="a/AGENTS.md">' }]), true);
  assert.equal(onlyResults([result, { type: "text", text: "and the tests" }]), false);
});

test("each command of the user's is told once, as it went last", () => {
  const hook = (command: string, state: "running" | "failed" | "done"): Step => ({ kind: "hook", command, state });
  const steps = [hook("fmt", "running"), hook("fmt", "done"), hook("test", "running"), hook("test", "failed"), hook("fmt", "running")];
  assert.deepEqual(hooksOf(steps), [{ command: "fmt", state: "running" }, { command: "test", state: "failed" }]);
  const note = "A command the user has run after your work failed. Put it right.\ntest\nExit code 1.";
  assert.equal(isNote(note), true);
  assert.equal(isNote("The task is not done yet: the user wants this command to succeed first. Find out why\nnpm test"), true);
  assert.equal(failedHooks(note), "test\nExit code 1.");
  assert.equal(failedHooks("The user took back x"), null);
});

test("the agents a call has at work are told with it", () => {
  const call = { id: "1", name: "investigate", input: {}, risk: "read" as const };
  const steps: Step[] = [
    { kind: "call", call, decision: "allow" },
    { kind: "sub", id: "1", index: 0, title: "Login", state: "running" },
    { kind: "sub", id: "1", index: 1, title: "Orders", state: "running", doing: "read_file" },
    { kind: "sub", id: "1", index: 0, title: "Login", state: "done" },
  ];
  assert.deepEqual(callsOf(steps)[0]?.subs, [
    { title: "Login", state: "done" },
    { title: "Orders", state: "running", doing: "read_file" },
  ]);
});

test("a sub-agent's change is shown with the call that asked it, and waits for the user", () => {
  const call = { id: "1", name: "investigate", input: {}, risk: "read" as const };
  const theirs = { ...edit, id: "1~0~2" };
  const of = { id: "1", index: 0, title: "Login" };
  const steps: Step[] = [
    { kind: "call", call, decision: "allow" },
    { kind: "sub", id: "1", index: 0, title: "Login", state: "running" },
    { kind: "call", call: theirs, decision: "ask", of },
  ];
  const calls = callsOf(steps);
  assert.equal(calls.length, 1);
  assert.deepEqual(waitingOf(calls), [{ call: theirs, decision: "ask", by: of }]);
  assert.equal(trailOf(steps, new Set(), new Set()).length, 1);
  assert.deepEqual(waitingOf(callsOf([...steps, { kind: "answered", id: "1~0~2", answer: { answer: "approve" } }])), []);
  assert.deepEqual(subOf("a~b~0~2"), { call: "a~b", index: 0 });
  assert.equal(subOf("1"), null);
});

test("a slash and the beginning of a name find commands", () => {
  const entries = ["review", "release", "fix"].map((name) => ({ name, description: "", kind: "command" as const }));
  const names = (text: string) => slashMatches(text, entries).map((entry) => entry.name);
  assert.deepEqual(names("/"), ["review", "release", "fix"]);
  assert.deepEqual(names("/RE"), ["review", "release"]);
  assert.deepEqual(names("/review "), []);
  assert.deepEqual(names("a /re"), []);
});

test("a run's end is told as what it was, one the user stopped not at all", () => {
  assert.equal(endedAs("done", null), "done");
  assert.equal(endedAs("budget", null), "failed");
  assert.equal(endedAs("failed", { code: "x" }), "failed");
  assert.equal(endedAs("stopped", null), null);
});
