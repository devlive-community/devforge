// The agent without a window: `devforge-server agent`, against a model of the test's own.
import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { test } from "node:test";

import { type Reply, model, settings } from "./model.ts";

const root = resolve(import.meta.dirname, "../../..");
const program = process.env.CLICK_SERVER_PROGRAM ?? join(root, `target/debug/devforge-server${process.platform === "win32" ? ".exe" : ""}`);
const plugins = join(root, "target/bundled-plugins");

const call = (id: string, name: string, input: unknown): Reply => ({
  delta: { role: "assistant", tool_calls: [{ index: 0, id, type: "function", function: { name, arguments: JSON.stringify(input) } }] },
  finish: "tool_calls",
});

test("the agent carries a task out without a window", async () => {
  const { server, url } = await model(({ messages }) => {
    const results = messages.filter((message) => message.role === "tool").map((message) => String(message.content));
    if (results.length === 0) return call("1", "edit_file", { path: "a.txt", oldText: "one", newText: "two" });
    if (results.length === 1) return call("2", "terminal_command", { command: "echo ran > ran.txt" });
    return { delta: { role: "assistant", content: `All said: ${results[1]?.slice(0, 20) ?? ""}` }, finish: "stop" };
  });
  const folder = mkdtempSync(join(tmpdir(), "agent-command-"));
  const project = join(folder, "project");
  const config = join(folder, "home/devforge/settings.json");
  for (const made of [project, dirname(config)]) mkdirSync(made, { recursive: true });
  mkdirSync(join(folder, "resources"));
  symlinkSync(plugins, join(folder, "resources/plugins"), "junction");
  writeFileSync(join(project, "a.txt"), "one\n");
  writeFileSync(config, JSON.stringify(settings(url)));
  const run = (...args: string[]) =>
    new Promise<{ code: number; out: string; told: string }>((done) => {
      const all = ["agent", "--home", join(folder, "home"), "--resources", join(folder, "resources"), "--project", project, ...args];
      execFile(program, all, { timeout: 60_000 }, (error, out, told) => done({ code: error ? Number(error.code ?? -1) : 0, out, told }));
    });
  try {
    const first = await run("--mode", "edit", "--output", "json", "Change", "it");
    assert.equal(first.code, 0, first.told);
    const about = JSON.parse(first.out) as Record<string, unknown>;
    assert.equal(about.finish, "done");
    assert.match(String(about.answer), /^All said: Error: The user/);
    assert.deepEqual(about.files, [{ path: "a.txt", status: "modified" }]);
    assert.deepEqual((about.declined as { tool: string }[]).map((one) => one.tool), ["terminal_command"]);
    assert.equal(readFileSync(join(project, "a.txt"), "utf8"), "two\n");

    // Only reading, nothing is changed; the answer alone goes to the output.
    const asked = await run("Change it again");
    assert.equal(asked.code, 0, asked.told);
    assert.match(asked.out, /^All said: /);
    assert.equal(readFileSync(join(project, "a.txt"), "utf8"), "two\n");

    const steps = (await run("--output", "events", "--session", String(about.session), "And now?")).out.trim().split("\n");
    assert.equal((JSON.parse(steps.at(-1) ?? "") as { kind: string }).kind, "result");

    // With leave for commands one runs, but not what a command of the user's holds up, and a
    // spending limit stops the run instead of being passed.
    rmSync(join(project, "ran.txt"), { force: true });
    writeFileSync(join(project, "a.txt"), "one\n");
    const ran = await run("--mode", "edit", "--commands", "--output", "json", "Change it");
    assert.equal(ran.code, 0, ran.told);
    assert.equal(readFileSync(join(project, "ran.txt"), "utf8"), "ran\n");
    writeFileSync(join(project, "a.txt"), "one\n");
    writeFileSync(config, JSON.stringify({ ...settings(url), "ai.hooks": [{ when: "before", command: "exit 1", files: "*.txt" }] }));
    const held = await run("--mode", "edit", "--commands", "--output", "json", "Change it");
    assert.deepEqual((JSON.parse(held.out) as { declined: { tool: string }[] }).declined.map((one) => one.tool), ["edit_file"]);
    assert.equal(readFileSync(join(project, "a.txt"), "utf8"), "one\n");
    writeFileSync(config, JSON.stringify({ ...settings(url), "ai.sessionTokens": 1 }));
    const limited = await run("--output", "json", "Change it");
    assert.equal(limited.code, 1, limited.out);
    assert.deepEqual((JSON.parse(limited.out) as { declined: { tool: string }[] }).declined.map((one) => one.tool), ["spending_limit"]);

    assert.equal((await run("--mode", "never", "x")).code, 2);
    const wrong = await run("--model", "nobody/tiny", "x");
    assert.equal(wrong.code, 1);
    assert.match(wrong.told, /ai.command-model-unknown/);
  } finally {
    server.close();
    rmSync(folder, { recursive: true, force: true });
  }
});
