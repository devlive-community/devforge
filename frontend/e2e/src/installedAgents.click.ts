// The Agent window working with agents installed on this computer: stand-ins that speak as Claude
// Code and Codex do.
import assert from "node:assert/strict";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

import { open } from "./app.ts";

const LINES = `
import { createInterface } from "node:readline";
import { writeFileSync, unlinkSync } from "node:fs";
const say = (m) => process.stdout.write(JSON.stringify(m) + "\\n");
const waiting = new Map();
const lines = (hear) => createInterface({ input: process.stdin }).on("line", (l) => hear(JSON.parse(l))).on("close", () => process.exit());
`;

const CLAUDE = `#!/usr/bin/env node
${LINES}
if (process.argv[2] !== "-p") process.exit(2);
const resumed = process.argv.includes("--resume");
const said = (text) => say({ type: "stream_event", parent_tool_use_id: null, event: { type: "content_block_delta", index: 0, delta: { type: "text_delta", text } } });
const result = (more) => say({ type: "result", subtype: "success", is_error: false, result: "", ...more });
let turn = 0;
let model = "default";
lines((m) => {
  const control = (response) => say({ type: "control_response", response: { subtype: "success", request_id: m.request_id, response } });
  if (m.request?.subtype === "initialize") return control({ models: [{ value: "default", displayName: "Default", description: "" }, { value: "small", displayName: "Small", description: "Fast answers" }] });
  if (m.request?.subtype === "set_model") {
    model = m.request.model;
    return control({});
  }
  if (m.type === "control_response") return waiting.get(m.response.request_id)?.(m.response.response);
  if (m.type === "control_request" && m.request.subtype === "interrupt") {
    say({ type: "control_response", response: { subtype: "success", request_id: m.request_id } });
    return say({ type: "result", subtype: "error_during_execution", is_error: true, errors: ["stopped"] });
  }
  if (m.type !== "user") return;
  if (resumed) return result(said("Going on with " + process.argv.at(-1)));
  turn += 1;
  if (m.message.content.at(-1).text === "Look") {
    turn -= 1;
    said(model + " sees " + m.message.content[0].source.media_type);
    return result({ total_cost_usd: 0.25, modelUsage: { small: { inputTokens: 1200, outputTokens: 34 } } });
  }
  if (m.message.content === "Ask me" || m.message.content?.[0]?.text === "Ask me") {
    const input = { questions: [{ question: "Which color?", header: "Color", multiSelect: false, options: [{ label: "Red", description: "Warm" }, { label: "Blue", description: "Cold" }] }] };
    waiting.set("q1", (answer) => result(said("You said " + answer.updatedInput.answers["Which color?"])));
    turn -= 1;
    return say({ type: "control_request", request_id: "q1", request: { subtype: "can_use_tool", tool_name: "AskUserQuestion", tool_use_id: "a1", input } });
  }
  if (turn === 2) return said("Thinking for long");
  if (turn === 3) return result({ is_error: true, result: "Out of credits" });
  said("I will ");
  said("change it.");
  const input = { file_path: process.cwd() + "/a.txt", old_string: "one", new_string: "two" };
  say({ type: "assistant", parent_tool_use_id: null, message: { model: "m", content: [{ type: "tool_use", id: "t1", name: "Edit", input }] } });
  waiting.set("r1", (answer) => {
    const ok = answer.behavior === "allow" && answer.updatedInput.new_string === "two";
    if (ok) writeFileSync(input.file_path, "two\\n");
    say({ type: "user", parent_tool_use_id: null, message: { role: "user", content: [{ type: "tool_result", tool_use_id: "t1", is_error: !ok, content: "edited" }] } });
    said("All set.");
    result();
  });
  say({ type: "control_request", request_id: "r1", request: { subtype: "can_use_tool", tool_name: "Edit", tool_use_id: "t1", input, permission_suggestions: [{ type: "setMode", mode: "acceptEdits" }] } });
});
`;

const CODEX = `#!/usr/bin/env node
${LINES}
if (process.argv[2] !== "app-server") process.exit(2);
const cwd = process.cwd();
lines((m) => {
  const answer = (result) => say({ id: m.id, result });
  const note = (method, params) => say({ method, params: { threadId: "th", turnId: "tu", ...params } });
  if (m.method === "initialize") return answer({ userAgent: "x" });
  if (m.method === "account/read") return answer({ account: { type: "chatgpt" }, requiresOpenaiAuth: true });
  if (m.method === "thread/list") return answer({ data: [{ id: "old", name: null, preview: "Count the tests", updatedAt: 1700000000 }] });
  if (m.method === "thread/resume") {
    const items = [{ type: "userMessage", id: "a", content: [{ type: "text", text: "Count the tests" }] }, { type: "agentMessage", id: "b", text: "There are twelve." }];
    return answer({ thread: { id: m.params.threadId, turns: [{ id: "t0", items }] } });
  }
  if (m.method === "model/list") return answer({ data: [{ model: "big", displayName: "Big", isDefault: true }, { model: "tiny", displayName: "Tiny" }] });
  if (m.method === "thread/start") return answer({ thread: { id: "th" } });
  if (m.method === "turn/start") {
    answer({ turn: { id: "tu", status: "inProgress", items: [] } });
    note("item/agentMessage/delta", { itemId: "m0", delta: "Using " + m.params.model + ". " });
    note("thread/tokenUsage/updated", { tokenUsage: { total: { inputTokens: 500, outputTokens: 5 }, last: { totalTokens: 300 }, modelContextWindow: 1000 } });
    note("turn/plan/updated", { plan: [{ step: "Write new.txt", status: "inProgress" }] });
    const item = { type: "fileChange", id: "f1", status: "inProgress", changes: [{ path: cwd + "/new.txt", kind: { type: "add" }, diff: "new" }] };
    note("item/started", { item });
    return say({ id: 77, method: "item/fileChange/requestApproval", params: { threadId: "th", turnId: "tu", itemId: "f1", startedAtMs: 1 } });
  }
  if (m.id === 77) {
    const ok = m.result.decision === "accept";
    if (ok) writeFileSync(cwd + "/new.txt", "new\\n");
    note("item/completed", { item: { type: "fileChange", id: "f1", status: ok ? "completed" : "declined", changes: [{ path: cwd + "/new.txt", kind: { type: "add" }, diff: "new" }] } });
    note("item/agentMessage/delta", { itemId: "m1", delta: "Wrote it." });
    note("turn/completed", { turn: { id: "tu", status: "completed", items: [] } });
  }
});
`;

const DOT = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

test("installed agents work in the project, ask, and their changes can be taken back", { skip: process.platform === "win32" }, async () => {
  const programs = mkdtempSync(join(tmpdir(), "devforge-agents-"));
  const program = (name: string, text: string) => {
    const file = join(programs, `${name}.mjs`);
    writeFileSync(file, text);
    chmodSync(file, 0o755);
    return file;
  };
  // Never the conversations of whoever runs this.
  process.env.CLAUDE_CONFIG_DIR = join(programs, "config");
  const app = await open(
    { "a.txt": "one\n" },
    { settings: { "ai.claudeProgram": program("claude", CLAUDE), "ai.codexProgram": program("codex", CODEX) } },
  );
  const { page, project } = app;
  const kept = join(programs, "config/projects", project.replace(/[^a-zA-Z0-9]/g, "-"));
  mkdirSync(kept, { recursive: true });
  const told = [
    { type: "user", message: { role: "user", content: "Tidy the readme" } },
    { type: "assistant", uuid: "u", message: { model: "m", content: [{ type: "text", text: "It is tidy now." }] } },
  ];
  writeFileSync(join(kept, "11-22.jsonl"), told.map((line) => `${JSON.stringify(line)}\n`).join(""));
  try {
    await page.getByRole("button", { name: "AI Agent", exact: true }).click();
    const choose = async (name: string) => {
      await page.getByRole("combobox", { name: "Agent", exact: true }).click();
      await page.getByRole("option", { name, exact: true }).click();
    };
    const send = async (text: string) => {
      await page.getByRole("textbox", { name: "Task" }).fill(text);
      await page.getByRole("button", { name: "Start", exact: true }).click();
    };
    const read = (name: string) => readFileSync(join(project, name), "utf8");
    const takeBack = async () => {
      await page.getByRole("button", { name: "Take back 1 changed file" }).click();
      await page.getByRole("dialog").getByRole("button", { name: "Take back" }).click();
      await page.getByRole("dialog").waitFor({ state: "hidden" });
    };

    await choose("Claude Code");
    await send("Ask me");
    const card = page.getByRole("group", { name: "Questions of the agent" });
    await card.getByRole("radio", { name: "Blue" }).click();
    await card.getByRole("button", { name: "Answer", exact: true }).click();
    await page.getByText("You said Blue").waitFor();
    // Another model is used at once, also for a picture; what it took is told.
    const pick = async (name: string) => {
      await page.getByRole("button", { name: "Model", exact: true }).click();
      await page.getByRole("option", { name, exact: true }).click();
    };
    await pick("Small");
    await page.locator('input[type="file"]').setInputFiles({ name: "dot.png", mimeType: "image/png", buffer: Buffer.from(DOT, "base64") });
    await page.getByRole("list", { name: "Pictures that go along" }).waitFor();
    await send("Look");
    await page.getByText("small sees image/png").waitFor();
    await page.getByText("1.2K tokens in, 34 out · $0.25").waitFor();
    await send("Change a.txt");
    await page.getByText("I will change it.").waitFor();
    await page.getByRole("button", { name: "Always allow" }).waitFor();
    assert.equal(read("a.txt"), "one\n");
    await page.getByRole("button", { name: "Allow", exact: true }).click();
    await page.getByText("All set.").waitFor();
    assert.equal(read("a.txt"), "two\n");
    await takeBack();
    assert.equal(read("a.txt"), "one\n");

    // A turn that is stopped is no error; one that fails says why.
    await send("Think");
    await page.getByText("Thinking for long").waitFor();
    await page.getByRole("button", { name: "Stop", exact: true }).click();
    await page.getByRole("button", { name: "Start", exact: true }).waitFor();
    assert.equal(await page.getByText("answered with an error").count(), 0);
    await send("Fail");
    await page.getByText("Out of credits").waitFor();

    await choose("Codex");
    await pick("Tiny");
    await send("Make new.txt");
    await page.getByText("Using tiny.").waitFor();
    await page.getByText("Context 300 of 1K").waitFor();
    await page.getByText("Write new.txt").waitFor();
    await page.getByRole("button", { name: "Allow", exact: true }).click();
    await page.getByText("Wrote it.").waitFor();
    assert.equal(read("new.txt"), "new\n");
    await takeBack();
    assert.equal(existsSync(join(project, "new.txt")), false);

    // The other one's talk is still there.
    await choose("Claude Code");
    await page.getByText("All set.").waitFor();

    // What was said before is read only once that is allowed.
    const history = page.getByRole("button", { name: "Earlier conversations" });
    await history.click();
    await page.getByRole("menuitem", { name: "Allow reading earlier conversations…" }).click();
    const settings = page.getByRole("dialog", { name: "Settings" });
    await settings.locator("div.border-b", { hasText: "ai.agentHistory" }).getByRole("switch").click();
    await settings.getByRole("button", { name: "Close" }).click();
    await settings.waitFor({ state: "hidden" });
    await history.click();
    await page.getByRole("textbox", { name: "Search by title" }).fill("nothing like it");
    await page.getByText("No conversation has these words").waitFor();
    await page.getByRole("textbox", { name: "Search by title" }).fill("readme");
    await page.getByRole("option", { name: "Tidy the readme" }).click();
    await page.getByText("It is tidy now.").waitFor();
    await send("And now?");
    await page.getByText("Going on with 11-22").waitFor();
    await choose("Codex");
    await history.click();
    await page.getByRole("option", { name: "Count the tests" }).click();
    await page.getByText("There are twelve.").waitFor();
  } finally {
    await app.close();
    rmSync(programs, { recursive: true, force: true });
  }
});
