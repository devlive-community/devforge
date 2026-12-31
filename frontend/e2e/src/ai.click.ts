// The chat and the agent, answered by a model of the test's own on this computer.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync, readdirSync, writeFileSync } from "node:fs";
import { access, readFile } from "node:fs/promises";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { homedir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";

import { choose, open, openFile } from "./app.ts";
import { type Asked, model, settings } from "./model.ts";

test("a question is answered with the file it mentions", async () => {
  let asked = "";
  const { server, url } = await model((request) => {
    asked = JSON.stringify(request.messages);
    return { delta: { role: "assistant", content: "It says **hello**." }, finish: "stop" };
  });
  const app = await open({ "note.txt": "hello from the note\n" }, { settings: settings(url) });
  const { page } = app;
  try {
    await page.getByRole("button", { name: "AI Chat", exact: true }).click();
    const window = page.getByRole("region", { name: "AI Chat", exact: true });
    await window.getByRole("textbox", { name: "Question" }).fill("What does @file:note.txt say?");
    await page.keyboard.press("Enter");
    await window.locator("strong", { hasText: "hello" }).waitFor({ timeout: 30_000 });
    assert.match(asked, /hello from the note/);
  } finally {
    await app.close();
    server.close();
  }
});

test("the agent changes a file once that is approved", async () => {
  const { server, url } = await model(({ messages }) =>
    messages.some((message) => message.role === "tool")
      ? { delta: { role: "assistant", content: "Changed it." }, finish: "stop" }
      : {
          delta: {
            role: "assistant",
            tool_calls: [{ index: 0, id: "call_1", type: "function", function: { name: "edit_file", arguments: JSON.stringify({ path: "note.txt", oldText: "hello", newText: "goodbye" }) } }],
          },
          finish: "tool_calls",
        },
  );
  const app = await open({ "note.txt": "hello from the note\n" }, { settings: settings(url) });
  const { page } = app;
  const text = () => readFile(join(app.project, "note.txt"), "utf8");
  try {
    await page.getByRole("button", { name: "AI Agent", exact: true }).click();
    const window = page.getByRole("region", { name: "AI Agent", exact: true });
    await window.getByRole("textbox", { name: "Task" }).fill("Say goodbye");
    await window.getByRole("button", { name: "Start", exact: true }).click();
    const approve = window.getByRole("button", { name: "Approve", exact: true });
    await approve.waitFor({ timeout: 30_000 });
    assert.equal(await text(), "hello from the note\n");
    await approve.click();
    await window.getByText("Changed it.").waitFor({ timeout: 30_000 });
    await assert.doesNotReject(async () => {
      for (const end = Date.now() + 10_000; (await text()) !== "goodbye from the note\n"; await page.waitForTimeout(100)) {
        if (Date.now() > end) throw new Error(`the file says ${await text()}`);
      }
    });
  } finally {
    await app.close();
    server.close();
  }
});

test("the agent's changes are accepted and rejected one by one in the editor", async () => {
  const edits = [
    ["line 3\n", "third line\n"],
    ["line 30\n", "thirtieth line\n"],
  ];
  const calls: { name: string; arguments: string }[] = [
    ...edits.map(([oldText, newText]) => ({ name: "edit_file", arguments: JSON.stringify({ path: "note.txt", oldText, newText }) })),
    { name: "create_file", arguments: JSON.stringify({ path: "made.txt", text: "made\n" }) },
  ];
  const { server, url } = await model(({ messages }) => {
    const call = calls[messages.filter((message) => message.role === "tool").length];
    if (!call) return { delta: { role: "assistant", content: "Changed them." }, finish: "stop" };
    const id = `call_${calls.indexOf(call)}`;
    return { delta: { role: "assistant", tool_calls: [{ index: 0, id, type: "function", function: call }] }, finish: "tool_calls" };
  });
  const lines = Array.from({ length: 40 }, (_, i) => `line ${i + 1}\n`);
  const app = await open({ "note.txt": lines.join("") }, { settings: settings(url) });
  const { page } = app;
  const until = async (what: () => Promise<boolean>, message: string) => {
    for (const end = Date.now() + 15_000; !(await what()); await page.waitForTimeout(100)) assert.ok(Date.now() < end, message);
  };
  const text = () => readFile(join(app.project, "note.txt"), "utf8");
  try {
    await openFile(page, "note.txt");
    await page.getByRole("button", { name: "AI Agent", exact: true }).click();
    const window = page.getByRole("region", { name: "AI Agent", exact: true });
    await window.getByRole("textbox", { name: "Task" }).fill("Spell the numbers");
    await window.getByRole("button", { name: "Start", exact: true }).click();
    await window.getByRole("button", { name: "Approve all edit_file calls" }).click({ timeout: 30_000 });
    await window.getByRole("button", { name: "Approve", exact: true }).click({ timeout: 30_000 });
    await window.getByText("Changed them.").waitFor({ timeout: 30_000 });
    // A file open without unsaved changes is saved again: what runs next reads the disk.
    await until(async () => (await text()).includes("thirtieth line"), "the file was not saved");
    await window.getByRole("heading", { name: "2 changed files to look at" }).waitFor();

    const bar = page.getByRole("toolbar", { name: "2 AI Agent changes to look at" });
    await bar.waitFor();
    // From a step to what it did.
    await window.getByRole("button", { name: "note.txt", exact: true }).nth(1).click();
    const change = page.getByRole("group", { name: "AI agent change" });
    await page.locator(".cm-line", { hasText: "thirtieth line" }).waitFor();
    // What the user types elsewhere is not the agent's.
    await page.locator(".cm-line", { hasText: "line 28" }).click();
    await page.keyboard.press("End");
    await page.keyboard.type(" mine");
    await bar.waitFor();
    await change.filter({ hasText: "line 30" }).getByRole("button", { name: "Reject", exact: true }).click();
    await page.getByRole("toolbar", { name: "1 AI Agent change to look at" }).getByRole("button", { name: "Next", exact: true }).click();
    await change.filter({ hasText: "line 3" }).getByRole("button", { name: "Accept", exact: true }).click();
    await page.locator(".cm-df-agent-top").waitFor({ state: "detached" });
    await window.getByRole("heading", { name: "1 changed file to look at" }).waitFor();
    await page.keyboard.press("ControlOrMeta+s");
    const wanted = lines.map((line, i) => (i === 2 ? "third line\n" : i === 27 ? "line 28 mine\n" : line)).join("");
    await until(async () => (await text()) === wanted, "the file is not as it was left");

    await window.getByRole("button", { name: "Reject the changes in made.txt" }).click();
    await page.getByRole("button", { name: "Reject", exact: true }).click();
    await until(() => access(join(app.project, "made.txt")).then(() => false, () => true), "the file is still there");
    await window.getByRole("heading", { name: /to look at/ }).waitFor({ state: "detached" });
  } finally {
    await app.close();
    server.close();
  }
});

const python = (() => {
  try {
    execFileSync("python3", ["--version"], { stdio: "ignore" });
    return false;
  } catch {
    return "python3 is not installed";
  }
})();

test("the agent renames a table everywhere and runs the tests of a file", { skip: python }, async () => {
  const calls = [
    { name: "find_usages", arguments: { path: "q.sql", symbol: "users" } },
    { name: "refactor_symbol", arguments: { path: "q.sql", symbol: "users", action: "rename", newName: "people" } },
    { name: "run_tests", arguments: { path: "test_sum.py" } },
  ];
  const results: string[] = [];
  const { server, url } = await model(({ messages }) => {
    const answers = messages.filter((message) => message.role === "tool");
    results.splice(0, results.length, ...answers.map((message) => JSON.stringify(message.content)));
    const call = calls[answers.length];
    if (!call) return { delta: { role: "assistant", content: "All done." }, finish: "stop" };
    const said = { name: call.name, arguments: JSON.stringify(call.arguments) };
    return {
      delta: { role: "assistant", tool_calls: [{ index: 0, id: `call_${answers.length}`, type: "function", function: said }] },
      finish: "tool_calls",
    };
  });
  const app = await open(
    {
      "q.sql": "SELECT name FROM users;\n",
      "schema.sql": "CREATE TABLE users (id int, name text);\n",
      "test_sum.py":
        "import unittest\n\n\nclass Sums(unittest.TestCase):\n    def test_good(self):\n        self.assertEqual(2, 2)\n\n" +
        "    def test_bad(self):\n        self.assertEqual(2, 3)\n",
    },
    { settings: settings(url) },
  );
  const { page } = app;
  try {
    await page.getByRole("button", { name: "AI Agent", exact: true }).click();
    const window = page.getByRole("region", { name: "AI Agent", exact: true });
    await window.getByRole("textbox", { name: "Task" }).fill("Call the table people");
    await window.getByRole("button", { name: "Start", exact: true }).click();
    const approve = window.getByRole("button", { name: "Approve", exact: true });
    await window.getByText("rename users → people (q.sql)").first().waitFor({ timeout: 30_000 });
    await approve.click();
    await window.getByText("test_sum.py", { exact: true }).first().waitFor({ timeout: 30_000 });
    await approve.click();
    await window.getByText("All done.").waitFor({ timeout: 60_000 });
    assert.match(results[0] ?? "", /q\.sql:1.*schema\.sql:1/);
    assert.match(await readFile(join(app.project, "q.sql"), "utf8"), /FROM people/);
    assert.match(await readFile(join(app.project, "schema.sql"), "utf8"), /TABLE people/);
    assert.match(results[2] ?? "", /1 passed, 1 failed.*test_bad/);
  } finally {
    await app.close();
    server.close();
  }
});

test("the agent follows the project's rules, keeps a list of steps and takes along what is added", async () => {
  const systems: string[] = [];
  const sent: string[] = [];
  let go = () => {};
  const added = new Promise<void>((done) => (go = done));
  const list = (first: string, second: string) => ({
    name: "update_tasks",
    arguments: JSON.stringify({ tasks: [{ title: "Read the note", status: first }, { title: "Write the answer", status: second }] }),
  });
  const calls = [list("active", "pending"), { name: "read_file", arguments: JSON.stringify({ path: "web/note.txt" }) }, list("done", "active")];
  const { server, url } = await model(async ({ messages }) => {
    systems.push(JSON.stringify(messages.filter((message) => message.role === "system")));
    sent.push(JSON.stringify(messages.filter((message) => message.role !== "system")));
    const at = messages.filter((message) => message.role === "tool").length;
    if (at === 1) await added;
    const call = calls[at];
    if (!call) return { delta: { role: "assistant", content: "Answered." }, finish: "stop" };
    return { delta: { role: "assistant", tool_calls: [{ index: 0, id: `call_${at}`, type: "function", function: call }] }, finish: "tool_calls" };
  });
  const app = await open({ "AGENTS.md": "Answer in rhymes.\n", "web/AGENTS.md": "Web needs spaces.\n", "web/note.txt": "hello\n" }, { settings: settings(url) });
  const { page } = app;
  try {
    await page.getByRole("button", { name: "AI Agent", exact: true }).click();
    const window = page.getByRole("region", { name: "AI Agent", exact: true });
    const box = window.getByRole("textbox", { name: "Task" });
    await box.fill("Answer the note");
    await window.getByRole("button", { name: "Start", exact: true }).click();
    const steps = window.getByRole("region", { name: "Steps of the task" });
    await steps.getByText("0 of 2 steps done").waitFor({ timeout: 30_000 });
    await box.fill("Keep it short");
    await window.getByRole("button", { name: "Add", exact: true }).click();
    await window.getByText("Goes along with the next step").waitFor();
    go();
    await window.getByText("Answered.").waitFor({ timeout: 30_000 });
    await steps.getByText("1 of 2 steps done").waitFor();
    assert.equal(await window.getByText("Goes along with the next step").count(), 0);
    assert.equal(await window.getByText("Keep it short", { exact: true }).count(), 1);
    assert.match(systems[0] ?? "", /Answer in rhymes/);
    assert.doesNotMatch(sent[1] ?? "", /Keep it short|Web needs spaces/);
    assert.match(sent.at(-1) ?? "", /Keep it short/);
    assert.match(sent.at(-1) ?? "", /Web needs spaces/);
  } finally {
    go();
    await app.close();
    server.close();
  }
});

test("the agent has two questions looked into side by side", async () => {
  let asked: string[] = [];
  let result = "";
  const { server, url } = await model(({ messages }) => {
    const system = JSON.stringify(messages.filter((message) => message.role === "system"));
    const answer = messages.find((message) => message.role === "tool");
    if (system.includes("for another agent")) {
      const question = JSON.stringify(messages.find((message) => message.role === "user")?.content);
      const path = question.includes("first") ? "one.txt" : "two.txt";
      if (system.includes("Read every word") !== (path === "two.txt")) throw new Error("told to the wrong one");
      if (answer) return { delta: { role: "assistant", content: `Found in ${path}: ${JSON.stringify(answer.content)}` }, finish: "stop" };
      asked = [...asked, path];
      const call = { name: "read_file", arguments: JSON.stringify({ path }) };
      return { delta: { role: "assistant", tool_calls: [{ index: 0, id: `sub_${path}`, type: "function", function: call }] }, finish: "tool_calls" };
    }
    if (answer) {
      result = JSON.stringify(answer.content);
      return { delta: { role: "assistant", content: "Both are known." }, finish: "stop" };
    }
    const questions = [
      { title: "The first file", question: "What does the first file say?" },
      { title: "The second file", question: "What does the second file say?", agent: "reader" },
    ];
    const call = { name: "investigate", arguments: JSON.stringify({ questions }) };
    return { delta: { role: "assistant", tool_calls: [{ index: 0, id: "call_0", type: "function", function: call }] }, finish: "tool_calls" };
  });
  const app = await open(
    { "one.txt": "alpha\n", "two.txt": "beta\n", ".devforge/agents/reader.md": "---\ndescription: Reads closely\n---\nRead every word.\n" },
    { settings: settings(url) },
  );
  const { page } = app;
  try {
    await page.getByRole("button", { name: "AI Agent", exact: true }).click();
    const window = page.getByRole("region", { name: "AI Agent", exact: true });
    await window.getByRole("textbox", { name: "Task" }).fill("/rea");
    await window.getByRole("option", { name: /\/reader.*Reads closely.*Agent/ }).waitFor();
    await window.getByRole("textbox", { name: "Task" }).fill("/investigate What do the files say?");
    await window.getByRole("button", { name: "Start", exact: true }).click();
    await window.getByText("Both are known.").waitFor({ timeout: 30_000 });
    assert.equal(await window.getByRole("img", { name: "Answered", exact: true }).count(), 2);
    assert.deepEqual([...asked].sort(), ["one.txt", "two.txt"]);
    assert.match(result, /The first file.*alpha.*The second file.*beta/);
  } finally {
    await app.close();
    server.close();
  }
});

test("a command of the project, a picture and a web page reach the model", async () => {
  const site = createServer((_, response) => {
    response.setHeader("content-type", "text/html");
    response.end("<html><head><title>Guide</title></head><body><script>no()</script><p>Use the blue one.</p></body></html>");
  });
  await new Promise<void>((done) => site.listen(0, "127.0.0.1", done));
  const address = `http://127.0.0.1:${(site.address() as AddressInfo).port}/guide`;
  let first = "";
  let pageText = "";
  const { server, url } = await model(({ messages }) => {
    const answer = messages.find((message) => message.role === "tool");
    if (answer) {
      pageText = JSON.stringify(answer.content);
      return { delta: { role: "assistant", content: "Blue it is." }, finish: "stop" };
    }
    first = JSON.stringify(messages);
    const call = { name: "read_web_page", arguments: JSON.stringify({ url: address }) };
    return { delta: { role: "assistant", tool_calls: [{ index: 0, id: "call_0", type: "function", function: call }] }, finish: "tool_calls" };
  });
  const app = await open(
    { ".devforge/commands/look.md": "---\ndescription: Look closely\n---\nLook at $ARGUMENTS twice.\n" },
    { settings: { ...settings(url), "ai.web": true, "ai.privateHosts": ["127.0.0.1"] } },
  );
  const { page } = app;
  try {
    await page.getByRole("button", { name: "AI Agent", exact: true }).click();
    const window = page.getByRole("region", { name: "AI Agent", exact: true });
    const box = window.getByRole("textbox", { name: "Task" });
    await box.fill("/lo");
    await window.getByRole("option", { name: /\/look.*Look closely/ }).waitFor();
    await box.press("Enter");
    assert.equal(await box.inputValue(), "/look ");
    await box.pressSequentially("this");
    const png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
    await window.locator("input[type=file]").setInputFiles({ name: "a.png", mimeType: "image/png", buffer: Buffer.from(png, "base64") });
    await window.getByRole("list", { name: "Pictures that go along" }).getByRole("img", { name: "Picture" }).waitFor();
    await window.getByRole("button", { name: "Start", exact: true }).click();
    await window.getByText(address).first().waitFor({ timeout: 30_000 });
    await window.getByRole("button", { name: "Approve", exact: true }).click();
    await window.getByText("Blue it is.").waitFor({ timeout: 30_000 });
    assert.match(first, /Look at this twice/);
    assert.ok(first.includes(`data:image/png;base64,${png}`));
    assert.match(pageText, /Guide.*Use the blue one/);
    assert.doesNotMatch(pageText, /no\(\)/);
    // The task shows what was typed and the picture, not what stood for it.
    assert.equal(await window.getByText("Look at this twice").count(), 0);
    assert.equal(await window.getByRole("img", { name: "Picture" }).count(), 1);
  } finally {
    await app.close();
    server.close();
    site.close();
  }
});

test("the agent works from the folder the user chooses", async () => {
  let asked = "";
  const { server, url } = await model((request) => {
    asked = JSON.stringify(request.messages);
    return { delta: { role: "assistant", content: "Looked." }, finish: "stop" };
  });
  const files = {
    ".gitignore": ".claude/\n",
    ".claude/CLAUDE.md": "Always test first.\n",
    ".claude/commands/look.md": "Look around closely.\n",
    ".claude/memory/MEMORY.md": "- The build needs JDK 21\n",
  };
  const app = await open(files, { settings: settings(url) });
  const { page } = app;
  try {
    await choose(page, "File", "Settings…");
    const dialog = page.getByRole("dialog", { name: "Settings" });
    await dialog.getByRole("button", { name: "AI", exact: true }).click();
    await dialog.getByRole("tab", { name: "Agent", exact: true }).click();
    const row = dialog.locator("div.border-b", { hasText: "ai.agentFolder" });
    await row.getByText("This project has no .devforge yet").waitFor();
    await row.getByRole("textbox").fill("../elsewhere");
    await row.getByRole("textbox").press("Enter");
    await row.getByText("Give a folder inside the project").waitFor();
    await row.getByRole("button", { name: "Browse" }).click();
    await page.getByRole("menuitem", { name: ".claude" }).click();
    await row.getByText("Commands: 1, skills: 0, agents: 0, remembered: 1").waitFor();
    assert.notEqual(await row.getByRole("textbox").getAttribute("aria-invalid"), "true");
    await dialog.getByRole("button", { name: "Close" }).click();

    await page.getByRole("button", { name: "AI Agent", exact: true }).click();
    const window = page.getByRole("region", { name: "AI Agent", exact: true });
    const box = window.getByRole("textbox", { name: "Task" });
    await box.fill("/look");
    await window.getByRole("option", { name: "/look" }).waitFor();
    await window.getByText("Add your own: .claude/commands/name.md").waitFor();
    await box.press("Escape");
    await box.press("Enter");
    await window.getByText("Looked.").waitFor({ timeout: 30_000 });
    for (const told of ["Always test first.", "Look around closely.", "The build needs JDK 21"]) assert.ok(asked.includes(told), told);
  } finally {
    await app.close();
    server.close();
  }
});

test("what a mention could name is offered while it is typed", async () => {
  let asked = "";
  const { server, url } = await model((request) => {
    asked = JSON.stringify(request.messages);
    return { delta: { role: "assistant", content: "Read." }, finish: "stop" };
  });
  const app = await open({ "src/deep/note.txt": "the note's words\n", "src/other.txt": "x\n" }, { settings: settings(url) });
  const { page } = app;
  try {
    await page.getByRole("button", { name: "AI Agent", exact: true }).click();
    const window = page.getByRole("region", { name: "AI Agent", exact: true });
    const box = window.getByRole("textbox", { name: "Task" });
    const list = window.getByRole("listbox", { name: "What can be mentioned" });
    await box.click();
    await box.pressSequentially("Read @");
    await list.getByRole("option", { name: "@problems" }).waitFor();
    await box.pressSequentially("fi");
    await box.press("Enter");
    assert.equal(await box.inputValue(), "Read @file:");
    await box.pressSequentially("note");
    await list.getByRole("option", { name: "note.txt" }).waitFor();
    await box.press("Tab");
    assert.equal(await box.inputValue(), "Read @file:src/deep/note.txt ");
    await list.waitFor({ state: "detached" });
    // Without a kind, files and folders are offered as well; Escape closes the list.
    await box.pressSequentially("in @deep");
    await list.getByRole("option", { name: "deep src Folder" }).click();
    assert.equal(await box.inputValue(), "Read @file:src/deep/note.txt in @folder:src/deep ");
    await box.pressSequentially("@oth");
    await list.getByRole("option", { name: "other.txt" }).waitFor();
    await box.press("Escape");
    await list.waitFor({ state: "detached" });
    await box.press("Enter");
    await window.getByText("Read.", { exact: true }).waitFor({ timeout: 30_000 });
    assert.match(asked, /the note's words/);
  } finally {
    await app.close();
    server.close();
  }
});

test("the agent and the chat tell how fast the model answers and what came from the cache", async () => {
  const { server, url } = await model(() => ({ delta: { role: "assistant", content: "Answered" }, finish: "stop", slowly: 30, cached: 617 }));
  const app = await open({ "a.txt": "x\n" }, { settings: settings(url) });
  const { page } = app;
  try {
    await page.getByRole("button", { name: "AI Agent", exact: true }).click();
    const agent = page.getByRole("region", { name: "AI Agent", exact: true });
    const task = agent.getByRole("textbox", { name: "Task" });
    await task.fill("Say something");
    await task.press("Enter");
    await agent.getByText(/^about [\d.]+ tokens\/s$/).waitFor({ timeout: 20_000 });
    // 30 tokens in the three seconds after the first.
    const line = agent.getByText(/ · (9|10|8)(\.\d)? tokens\/s · first token after [\d.]+ s · 50% from cache/);
    await line.waitFor({ timeout: 20_000 });
    // All of it in one line, however narrow the window is.
    assert.ok(((await line.boundingBox())?.height ?? 99) < 24);
    await agent.getByRole("button", { name: "Trace" }).click();
    const trace = page.getByRole("dialog", { name: "Trace" });
    await trace.getByRole("listitem").getByText("50%", { exact: true }).waitFor({ timeout: 20_000 });
    await trace.getByRole("listitem").getByText(/tokens\/s$/).waitFor({ timeout: 20_000 });
    await trace.getByRole("button", { name: "Close" }).click();

    await page.getByRole("button", { name: "AI Chat", exact: true }).click();
    const chat = page.getByRole("region", { name: "AI Chat", exact: true });
    const question = chat.getByRole("textbox").first();
    await question.fill("Say something");
    await question.press("Enter");
    await chat.getByText(/tokens\/s · first token after [\d.]+ s · 50% from cache$/).waitFor({ timeout: 20_000 });
    await chat.getByText("1234 in · 30 out").waitFor({ timeout: 20_000 });
  } finally {
    await app.close();
    server.close();
  }
});

test("a session is given another model and tells what it took", async () => {
  const asked: string[] = [];
  const { server, url } = await model((request) => {
    asked.push((request as Asked & { model: string }).model);
    return { delta: { role: "assistant", content: "Answered." }, finish: "stop" };
  });
  const app = await open({ "a.txt": "x\n" }, { settings: settings(url) });
  const { page } = app;
  try {
    await page.getByRole("button", { name: "AI Agent", exact: true }).click();
    const window = page.getByRole("region", { name: "AI Agent", exact: true });
    const choice = window.getByRole("combobox", { name: "Model", exact: true });
    await choice.getByText("From settings: tiny").waitFor();
    await choice.click();
    await page.getByRole("option", { name: /^other · / }).click();
    const box = window.getByRole("textbox", { name: "Task" });
    await box.fill("Say something");
    await box.press("Enter");
    await window.getByText("This task: 1.2K tokens in, 30 out").waitFor({ timeout: 30_000 });
    await box.fill("And more");
    await box.press("Enter");
    await window.getByText("Session: 2.5K in, 60 out").waitFor({ timeout: 30_000 });
    assert.deepEqual(asked, ["other", "other"]);
    // What it cost, once the user says what the model does.
    assert.equal(await window.getByText(/about/).count(), 0);
    await choose(page, "File", "Settings…");
    const dialog = page.getByRole("dialog", { name: "Settings" });
    await dialog.getByRole("navigation").getByRole("button", { name: "AI", exact: true }).click();
    await dialog.getByRole("textbox", { name: "Currency" }).waitFor();
    await dialog.getByRole("combobox", { name: "Model", exact: true }).last().click();
    await page.getByRole("option", { name: /^other · / }).click();
    await dialog.getByRole("textbox", { name: "Currency" }).fill("¥");
    await dialog.getByRole("textbox", { name: "Input", exact: true }).fill("1000,0");
    await dialog.getByRole("textbox", { name: "Output", exact: true }).fill("ten");
    await dialog.getByText("Give amounts such as 2.5").waitFor();
    await dialog.getByRole("textbox", { name: "Output", exact: true }).fill("10000");
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: join(process.env.CLICK_SHOTS, "prices.png") });
    await dialog.getByRole("button", { name: "Save", exact: true }).last().click();
    await dialog.getByRole("button", { name: "Close" }).click();
    await window.getByText("Session: 2.5K in, 60 out · about ¥3.07").waitFor();
    // Another session begins with it too; the first one's choice comes back with it.
    await window.getByRole("button", { name: "New session", exact: true }).click();
    await choice.click();
    await page.getByRole("option", { name: /^From settings/ }).click();
    await window.getByRole("button", { name: "Sessions" }).click();
    await page.getByRole("textbox", { name: "Search in sessions" }).fill("nothing like it");
    await page.getByText("No session has these words").waitFor();
    // Found by an answer, not by the title.
    await page.getByRole("textbox", { name: "Search in sessions" }).fill("answered");
    await page.getByRole("option", { name: "Say something" }).getByText("Answered.").waitFor();
    await page.keyboard.press("Enter");
    await choice.getByText(/^other/).waitFor();
    await page.evaluate(() => Object.assign(navigator.clipboard, { writeText: (text: string) => Promise.resolve(Object.assign(globalThis, { copied: text })) }));
    await window.getByText("Answered.").first().hover();
    await window.getByRole("button", { name: "Copy answer" }).first().click();
    await window.getByRole("button", { name: "Copied" }).waitFor();
    assert.equal(await page.evaluate(() => (globalThis as unknown as { copied: string }).copied), "Answered.");
    // The button is below the words it copies.
    const [words, button] = [await window.getByText("Answered.").first().boundingBox(), await window.getByRole("button", { name: /^(Copy answer|Copied)$/ }).first().boundingBox()];
    assert.ok(words && button && button.y >= words.y + words.height - 2);
    await window.getByRole("button", { name: "Export session" }).click();
    const saved = (await page.getByText(/^Saved to /).textContent()) ?? "";
    assert.equal(await readFile(saved.replace("Saved to ", ""), "utf8"), "# Say something\n\n## You\n\nSay something\n\n## Agent\n\nAnswered.\n\n## You\n\nAnd more\n\n## Agent\n\nAnswered.\n");
  } finally {
    await app.close();
    server.close();
  }
});

test("an earlier message is changed and sent again", async () => {
  const heard: string[] = [];
  const { server, url } = await model((request) => {
    heard.push(JSON.stringify(request.messages));
    return { delta: { role: "assistant", content: `Answer ${heard.length}.` }, finish: "stop" };
  });
  const app = await open({ "a.txt": "x\n" }, { settings: settings(url) });
  const { page } = app;
  try {
    await page.getByRole("button", { name: "AI Agent", exact: true }).click();
    const window = page.getByRole("region", { name: "AI Agent", exact: true });
    const box = window.getByRole("textbox", { name: "Task" });
    // The user looks elsewhere: the system is to tell of the end.
    const notices: string[] = [];
    page.on("request", (request) => {
      const body = request.postData() ?? "";
      if (body.includes("shell/notify")) notices.push(body);
    });
    await page.evaluate(() => (document.hasFocus = () => false));
    for (const [i, words] of ["Say apples", "Say pears"].entries()) {
      await box.fill(words);
      await box.press("Enter");
      await window.getByText(`Answer ${i + 1}.`).waitFor({ timeout: 30_000 });
    }
    await window.getByText("This task:").waitFor();
    await window.getByText("Say apples").last().hover();
    await window.getByRole("button", { name: "Edit message" }).first().click();
    const changed = window.getByRole("textbox", { name: "Changed message" });
    await changed.fill("Say plums");
    await window.getByRole("button", { name: "Send again" }).click();
    await window.getByText("Answer 3.").waitFor({ timeout: 30_000 });
    assert.equal(await window.getByText("Say pears").count(), 0);
    assert.equal(await window.getByText("Answer 1.").count(), 0);
    assert.ok(notices[0]?.includes("The agent is done") && notices[0].includes("Say apples"));
    assert.ok(heard[2]?.includes("Say plums") && !heard[2].includes("apples"));

    // Another session goes on from an answer, and this one stays.
    await box.fill("Say cherries");
    await box.press("Enter");
    await window.getByText("Answer 4.").waitFor({ timeout: 30_000 });
    await window.getByText("This task:").waitFor();
    await window.getByText("Answer 3.").hover();
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: join(process.env.CLICK_SHOTS, "agent-fork.png") });
    await window.getByRole("button", { name: "Go on from here in a new session" }).first().click();
    await window.getByText("Answer 4.").waitFor({ state: "detached" });
    await window.getByText("Answer 3.").waitFor();
    await box.fill("Say figs");
    await box.press("Enter");
    await window.getByText("Answer 5.").waitFor({ timeout: 30_000 });
    assert.ok(heard[4]?.includes("Say plums") && !heard[4].includes("cherries"));
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: join(process.env.CLICK_SHOTS, "agent-forked.png") });
  } finally {
    await app.close();
    server.close();
  }
});

test("the agent leaves a command running and reads what it says later", async () => {
  const { server, url } = await model((request) => {
    const results = request.messages.filter((message) => message.role === "tool").map((message) => String(message.content));
    const call = (id: string, name: string, input: unknown) => ({
      delta: { role: "assistant", tool_calls: [{ index: 0, id, type: "function", function: { name, arguments: JSON.stringify(input) } }] },
      finish: "tool_calls",
    });
    if (!results.length) return call("c1", "terminal_command", { command: "echo serving; sleep 2; echo later; sleep 60", background: true, timeoutSeconds: 1 });
    const run = Number(/run (\d+)/.exec(results[0] ?? "")?.[1]);
    if (!results.at(-1)?.includes("later")) return call(`c${results.length + 1}`, "get_run_output", { run });
    return { delta: { role: "assistant", content: `It says ${results.at(-1)?.includes("serving") ? "all" : "little"}.` }, finish: "stop" };
  });
  const app = await open({ "a.txt": "x\n" }, { settings: settings(url) });
  const { page } = app;
  try {
    await page.getByRole("button", { name: "AI Agent", exact: true }).click();
    const window = page.getByRole("region", { name: "AI Agent", exact: true });
    const box = window.getByRole("textbox", { name: "Task" });
    await box.fill("Serve it");
    await box.press("Enter");
    await window.getByRole("button", { name: "Approve", exact: true }).click();
    await window.getByText("It says all.").waitFor({ timeout: 30_000 });
  } finally {
    await app.close();
    server.close();
  }
});

test("what the user has for every project counts, is remembered with approval and removed", async () => {
  let asked = "";
  const { server, url } = await model((request) => {
    asked = JSON.stringify(request.messages);
    if (request.messages.some((message) => message.role === "tool")) return { delta: { role: "assistant", content: "Kept." }, finish: "stop" };
    const input = JSON.stringify({ name: "commits", text: "Likes small commits" });
    return { delta: { role: "assistant", tool_calls: [{ index: 0, id: "c1", type: "function", function: { name: "remember", arguments: input } }] }, finish: "tool_calls" };
  });
  const app = await open({ "a.txt": "x\n" }, { settings: settings(url) });
  const { page } = app;
  const mine = async (setting = "ai.personalFolder") => {
    await choose(page, "File", "Settings…");
    const dialog = page.getByRole("dialog", { name: "Settings" });
    await dialog.getByRole("button", { name: "AI", exact: true }).click();
    await dialog.getByRole("tab", { name: "Agent", exact: true }).click();
    return dialog.locator("div.border-b", { hasText: setting });
  };
  try {
    let row = await mine();
    await row.getByRole("textbox").fill("not/whole");
    await row.getByRole("textbox").press("Enter");
    await row.getByText("Give the full path of a folder").waitFor();
    await row.getByRole("button", { name: "Browse" }).click();
    await page.getByRole("menuitem", { name: "DevForge’s own folder" }).click();
    await row.getByRole("button", { name: "Edit rules" }).click();
    const editor = page.locator(".cm-content, [contenteditable=true]").first();
    await editor.click();
    await page.keyboard.type("Answer briefly.");
    await page.keyboard.press("ControlOrMeta+s");
    // The agent reads what is on the disk.
    const home = join(dirname(app.project), "home");
    const saved = () => readdirSync(home, { recursive: true, encoding: "utf8" }).some((path) => path.endsWith("AGENTS.md") && readFileSync(join(home, path), "utf8").includes("Answer briefly."));
    for (let left = 100; left > 0 && !saved(); left -= 1) await page.waitForTimeout(100);
    assert.ok(saved(), "the rules were not saved");

    await page.getByRole("button", { name: "AI Agent", exact: true }).click();
    const window = page.getByRole("region", { name: "AI Agent", exact: true });
    const box = window.getByRole("textbox", { name: "Task" });
    await box.fill("Remember that I like small commits");
    await box.press("Enter");
    await window.getByRole("button", { name: "Approve", exact: true }).click();
    await window.getByText("Kept.").waitFor({ timeout: 30_000 });
    assert.ok(asked.includes("Answer briefly."));

    row = await mine("ai.extras");
    await row.getByRole("combobox", { name: "Where they count" }).click();
    await page.getByRole("option", { name: "All my projects" }).click();
    await row.getByRole("button", { name: "commits", exact: true }).waitFor();
    await row.getByRole("button", { name: "Remove commits" }).click();
    await page.getByRole("button", { name: "Move to trash" }).click();
  } finally {
    await app.close();
    server.close();
  }
});

test("skills are found, taken over and made in the settings, and sub-agents get their own model", async () => {
  const used: string[] = [];
  const { server, url } = await model(({ model: name, messages }) => {
    const sub = JSON.stringify(messages[0]).includes("for another agent");
    used.push(`${sub ? "sub" : "agent"} ${name}`);
    if (sub || messages.some((message) => message.role === "tool")) return { delta: { role: "assistant", content: "Known." }, finish: "stop" };
    const input = JSON.stringify({ questions: [{ title: "One", question: "What is one?" }] });
    return { delta: { role: "assistant", tool_calls: [{ index: 0, id: "c1", type: "function", function: { name: "investigate", arguments: input } }] }, finish: "tool_calls" };
  });
  const base = settings(url);
  const roles = { ...base["ai.roles"], subagent: { ...base["ai.roles"].agent, model: "small" } };
  const app = await open({ "a.txt": "x\n", ".claude/skills/draw/SKILL.md": "---\ndescription: How to draw\n---\nDraw.\n" }, { settings: { ...base, "ai.roles": roles } });
  const { page } = app;
  const row = async () => {
    await choose(page, "File", "Settings…");
    const dialog = page.getByRole("dialog", { name: "Settings" });
    await dialog.getByRole("button", { name: "AI", exact: true }).click();
    await dialog.getByRole("tab", { name: "Agent", exact: true }).click();
    return dialog.locator("div.border-b", { hasText: "ai.extras" });
  };
  try {
    let skills = await row();
    await skills.getByText("The agent finds nothing here yet.").waitFor();
    await skills.getByText("1 more is in .claude").waitFor();
    await skills.getByRole("button", { name: "Use .claude" }).click();
    await skills.getByRole("button", { name: "draw", exact: true }).getByText("How to draw").waitFor();
    await skills.getByRole("button", { name: "New…" }).click();
    const asked = page.getByRole("dialog", { name: "New skill, agent or command" });
    await asked.getByRole("textbox", { name: "Name", exact: true }).fill("draw");
    await asked.getByRole("textbox", { name: "What it is for" }).fill("How we ship");
    await asked.getByRole("button", { name: "Create" }).click();
    await asked.getByText("There is already one called draw").waitFor();
    await asked.getByRole("textbox", { name: "Name", exact: true }).fill("ship");
    await asked.getByRole("button", { name: "Create" }).click();
    await page.getByRole("tab", { name: "SKILL.md" }).waitFor();
    assert.match(await readFile(join(app.project, ".claude/skills/ship/SKILL.md"), "utf8"), /^---\nname: ship\ndescription: How we ship\n---\n\nWrite here/);
    skills = await row();
    await skills.getByRole("button", { name: "draw is on. Click to turn it off." }).click();
    await skills.getByRole("button", { name: "draw is off, so the agent does not know it. Click to turn it on." }).waitFor();
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: join(process.env.CLICK_SHOTS, "extra-off.png") });
    await skills.getByRole("button", { name: "Remove draw" }).click();
    await page.getByRole("button", { name: "Move to trash" }).click();
    await skills.getByRole("button", { name: "Remove draw" }).waitFor({ state: "hidden" });
    await skills.getByRole("button", { name: "ship", exact: true }).waitFor();
    await page.getByRole("dialog", { name: "Settings" }).getByRole("button", { name: "Close" }).first().click();

    await page.getByRole("button", { name: "AI Agent", exact: true }).click();
    const window = page.getByRole("region", { name: "AI Agent", exact: true });
    await window.getByRole("textbox", { name: "Task" }).fill("Look");
    await window.getByRole("button", { name: "Start", exact: true }).click();
    await window.getByText("Known.", { exact: true }).last().waitFor({ timeout: 30_000 });
    assert.deepEqual(used, [`agent ${base["ai.roles"].agent.model}`, "sub small", `agent ${base["ai.roles"].agent.model}`]);
  } finally {
    await app.close();
    server.close();
  }
});

test("a sub-agent that may changes files, each approved by name and taken back alone", async () => {
  const told: string[] = [];
  const say = (content: string) => ({ delta: { role: "assistant", content }, finish: "stop" });
  const use = (id: string, name: string, input: unknown) => ({
    delta: { role: "assistant", tool_calls: [{ index: 0, id, type: "function", function: { name, arguments: JSON.stringify(input) } }] },
    finish: "tool_calls",
  });
  const { server, url } = await model(({ messages }) => {
    const results = messages.filter((message) => message.role === "tool");
    if (!JSON.stringify(messages[0]).includes("for another agent")) {
      if (results.length) return say("Both parts are done.");
      const part = (title: string, path: string) => ({ title, question: `Change ${path}`, agent: "writer" });
      return use("c1", "investigate", { questions: [part("Login page", "a.txt"), part("Order list", "b.txt")] });
    }
    const path = JSON.stringify(messages).includes("Change a.txt") ? "a.txt" : "b.txt";
    if (results.length === 0) return use("r", "read_file", { path });
    if (results.length === 1) return use("e", "edit_file", { path, oldText: "x", newText: `new ${path}` });
    told.push(String(results[1]?.content));
    return say(`Changed ${path}.`);
  });
  const files = { "a.txt": "x\n", "b.txt": "x\n", ".devforge/agents/writer.md": "---\ndescription: Writes parts\n---\nWrite.\n" };
  const app = await open(files, { settings: settings(url) });
  const { page } = app;
  const read = (path: string) => readFile(join(app.project, path), "utf8");
  try {
    await choose(page, "File", "Settings…");
    const dialog = page.getByRole("dialog", { name: "Settings" });
    await dialog.getByRole("button", { name: "AI", exact: true }).click();
    await dialog.getByRole("tab", { name: "Agent", exact: true }).click();
    await dialog.getByRole("button", { name: "writer only reads. Click to let it change files." }).click();
    await dialog.getByRole("button", { name: "writer may change files. Click to let it only read." }).waitFor();
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: join(process.env.CLICK_SHOTS, "sub-allow.png") });
    await dialog.getByRole("button", { name: "Close" }).click();
    await dialog.waitFor({ state: "hidden" });
    await page.getByRole("button", { name: "AI Agent", exact: true }).click();
    const window = page.getByRole("region", { name: "AI Agent", exact: true });
    const box = window.getByRole("textbox", { name: "Task" });
    await box.fill("Change both");
    await box.press("Enter");
    const cards = window.getByRole("list", { name: "Changes of the sub-agents" }).getByRole("listitem");
    const login = cards.filter({ hasText: "Login page" });
    const orders = cards.filter({ hasText: "Order list" });
    await login.waitFor({ timeout: 30_000 });
    await orders.waitFor({ timeout: 30_000 });
    assert.equal(await window.getByRole("button", { name: /Approve all/ }).count(), 0);
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: join(process.env.CLICK_SHOTS, "sub-ask.png") });
    await login.getByRole("button", { name: "Approve", exact: true }).click();
    await orders.getByRole("button", { name: "Approve", exact: true }).click();
    await window.getByText("Both parts are done.").waitFor({ timeout: 30_000 });
    await login.getByText("Sub-agent: Login page").waitFor();
    assert.deepEqual([await read("a.txt"), await read("b.txt")], ["new a.txt\n", "new b.txt\n"]);
    await window.getByRole("button", { name: "Review changes" }).click();
    const review = page.getByRole("dialog", { name: "Changes of this session" });
    const step = review.getByRole("listitem").filter({ hasText: "Login page" });
    await step.getByRole("button", { name: "Take back this sub-agent only" }).waitFor();
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: join(process.env.CLICK_SHOTS, "sub-review.png") });
    await step.getByRole("button", { name: "Take back this sub-agent only" }).click();
    await page.getByRole("button", { name: "Take back", exact: true }).click();
    await step.getByText("Taken back").waitFor();
    assert.deepEqual([await read("a.txt"), await read("b.txt")], ["x\n", "new b.txt\n"]);
    assert.equal(told.length, 2);
  } finally {
    await app.close();
    server.close();
  }
});

test("a command of the user's runs after the agent changed a file and tells it what failed", async () => {
  let told = "";
  const { server, url } = await model((request) => {
    const last = request.messages[request.messages.length - 1];
    if (JSON.stringify(last).includes("A command the user has run")) {
      told = JSON.stringify(last);
      return { delta: { role: "assistant", content: "The check is right to fail." }, finish: "stop" };
    }
    if (request.messages.some((message) => message.role === "tool")) return { delta: { role: "assistant", content: "Changed it." }, finish: "stop" };
    const input = JSON.stringify({ path: "a.txt", oldText: "x", newText: "y" });
    return { delta: { role: "assistant", tool_calls: [{ index: 0, id: "c1", type: "function", function: { name: "edit_file", arguments: input } }] }, finish: "tool_calls" };
  });
  const app = await open({ "a.txt": "x\n" }, { settings: settings(url) });
  const { page } = app;
  try {
    await choose(page, "File", "Settings…");
    const dialog = page.getByRole("dialog", { name: "Settings" });
    await dialog.getByRole("button", { name: "AI", exact: true }).click();
    await dialog.getByRole("tab", { name: "Agent", exact: true }).click();
    const add = async (command: string, when?: string) => {
      await dialog.getByRole("button", { name: "New command" }).click();
      await dialog.getByRole("textbox", { name: "Command", exact: true }).fill(command);
      if (when) {
        await dialog.getByRole("combobox", { name: "When it runs" }).click();
        await page.getByRole("option", { name: when }).click();
      }
      await dialog.getByRole("button", { name: "Save", exact: true }).click();
      await dialog.getByRole("option", { name: command }).waitFor();
    };
    await add("echo checked >> {files}");
    await add("echo two tests are broken; exit 1", "At the end of a task");
    await dialog.getByRole("button", { name: "Close" }).click();
    await dialog.waitFor({ state: "hidden" });
    await page.getByRole("button", { name: "AI Agent", exact: true }).click();
    const window = page.getByRole("region", { name: "AI Agent", exact: true });
    const box = window.getByRole("textbox", { name: "Task" });
    await box.fill("Change a.txt");
    await box.press("Enter");
    await window.getByRole("button", { name: "Approve", exact: true }).click();
    await window.getByText("The check is right to fail.").waitFor({ timeout: 30_000 });
    assert.match(told, /two tests are broken/);
    assert.equal(await readFile(join(app.project, "a.txt"), "utf8"), "y\nchecked\n");
    await window.getByRole("status").filter({ hasText: "exit 1" }).getByText("failed", { exact: true }).waitFor();
  } finally {
    await app.close();
    server.close();
  }
});

test("a check of the user's blocks a call before it runs, or has them asked", async () => {
  let told = "";
  const paths = ["db/a.sql", "a.txt"];
  const { server, url } = await model((request) => {
    const results = request.messages.filter((message) => message.role === "tool");
    told = JSON.stringify(results);
    const path = paths[results.length];
    if (!path) return { delta: { role: "assistant", content: "Only one was changed." }, finish: "stop" };
    const input = JSON.stringify({ path, oldText: "x", newText: "y" });
    return { delta: { role: "assistant", tool_calls: [{ index: 0, id: `c${results.length}`, type: "function", function: { name: "edit_file", arguments: input } }] }, finish: "tool_calls" };
  });
  const app = await open({ "a.txt": "x\n", "db/a.sql": "x\n" }, { settings: { ...settings(url), "ai.hooks": [{ when: "before", command: "echo look twice; exit 1", files: "*.txt" }] } });
  const { page } = app;
  try {
    await choose(page, "File", "Settings…");
    const dialog = page.getByRole("dialog", { name: "Settings" });
    await dialog.getByRole("button", { name: "AI", exact: true }).click();
    await dialog.getByRole("tab", { name: "Agent", exact: true }).click();
    await dialog.getByRole("button", { name: "New command" }).click();
    await dialog.getByRole("textbox", { name: "Command", exact: true }).fill("echo the database is off limits; exit 2");
    await dialog.getByRole("combobox", { name: "When it runs" }).click();
    await page.getByRole("option", { name: "Before a tool runs", exact: true }).click();
    await dialog.getByRole("textbox", { name: "Files it is for" }).fill("db/");
    await dialog.getByRole("textbox", { name: "Tools it looks at" }).fill("edit_* write_*");
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: join(process.env.CLICK_SHOTS, "hook-before.png") });
    await dialog.getByRole("button", { name: "Save", exact: true }).click();
    await dialog.getByRole("option", { name: /off limits/ }).waitFor();
    await dialog.getByRole("button", { name: "Close" }).click();
    await dialog.waitFor({ state: "hidden" });
    await page.getByRole("button", { name: "AI Agent", exact: true }).click();
    const window = page.getByRole("region", { name: "AI Agent", exact: true });
    const box = window.getByRole("textbox", { name: "Task" });
    await box.fill("Change both");
    await box.press("Enter");
    // The first never asked; the second says why it does.
    await window.getByText("Blocked by your check").waitFor({ timeout: 30_000 });
    await window.getByText("look twice").last().waitFor({ timeout: 30_000 });
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: join(process.env.CLICK_SHOTS, "hook-held.png") });
    await window.getByRole("button", { name: "Approve", exact: true }).click();
    await window.getByText("Only one was changed.").waitFor({ timeout: 30_000 });
    assert.match(told, /the database is off limits/);
    assert.equal(await readFile(join(app.project, "db/a.sql"), "utf8"), "x\n");
    assert.equal(await readFile(join(app.project, "a.txt"), "utf8"), "y\n");
  } finally {
    await app.close();
    server.close();
  }
});

test("a task goes on until the user's command succeeds", async () => {
  const told: string[] = [];
  const { server, url } = await model((request) => {
    const results = request.messages.filter((message) => message.role === "tool").length;
    told.splice(0, told.length, ...request.messages.map((message) => JSON.stringify(message.content)));
    const again = told.some((text) => text.includes("The task is not done yet"));
    // It ends too early; told so, it makes the file the command looks for.
    if (!again || results > 0) return { delta: { role: "assistant", content: again ? "Now it is there." : "All done." }, finish: "stop" };
    const input = JSON.stringify({ path: "made.txt", text: "made\n" });
    return { delta: { role: "assistant", tool_calls: [{ index: 0, id: "c0", type: "function", function: { name: "create_file", arguments: input } }] }, finish: "tool_calls" };
  });
  const app = await open({ "a.txt": "x\n" }, { settings: settings(url) });
  const { page } = app;
  try {
    await page.getByRole("button", { name: "AI Agent", exact: true }).click();
    const window = page.getByRole("region", { name: "AI Agent", exact: true });
    await window.getByRole("button", { name: "Done only when a command succeeds" }).click();
    await window.getByRole("textbox", { name: "Command that has to succeed" }).fill("git hash-object made.txt");
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: join(process.env.CLICK_SHOTS, "goal-asked.png") });
    const box = window.getByRole("textbox", { name: "Task" });
    await box.fill("Make it");
    await box.press("Enter");
    await window.getByText(/failed, the agent goes on \(1 of 10\)/).waitFor({ timeout: 30_000 });
    await window.getByRole("button", { name: "Approve", exact: true }).click();
    await window.getByText("Now it is there.").waitFor({ timeout: 30_000 });
    await window.getByText("succeeded", { exact: true }).waitFor({ timeout: 30_000 });
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: join(process.env.CLICK_SHOTS, "goal-met.png") });
    assert.equal(await readFile(join(app.project, "made.txt"), "utf8"), "made\n");
    // It is there for the next task, and leaves the keys where they are.
    const command = window.getByRole("textbox", { name: "Command that has to succeed" });
    assert.equal(await command.inputValue(), "git hash-object made.txt");
    assert.equal(await command.evaluate((field) => field === document.activeElement), false);
  } finally {
    await app.close();
    server.close();
  }
});

test("the agent asks before it goes past a limit of the user's", async () => {
  let asked = 0;
  const { server, url } = await model(() => {
    asked += 1;
    if (asked % 2 === 0) return { delta: { role: "assistant", content: `Answer ${asked / 2}` }, finish: "stop" };
    const input = JSON.stringify({ path: "a.txt" });
    return { delta: { role: "assistant", tool_calls: [{ index: 0, id: `c${asked}`, type: "function", function: { name: "read_file", arguments: input } }] }, finish: "tool_calls" };
  });
  const app = await open({ "a.txt": "x\n" }, { settings: { ...settings(url), "ai.sessionTokens": 1 } });
  const { page } = app;
  try {
    await page.getByRole("button", { name: "AI Agent", exact: true }).click();
    const window = page.getByRole("region", { name: "AI Agent", exact: true });
    const box = window.getByRole("textbox", { name: "Task" });
    const asks = window.getByRole("group", { name: "Spending limit reached" });
    await box.fill("Look");
    await box.press("Enter");
    await asks.getByText(/^This session has used [\d,]+ tokens\. Your limit for a session is 1 token\.$/).waitFor({ timeout: 30_000 });
    assert.equal(asked, 1);
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: join(process.env.CLICK_SHOTS, "spending.png") });
    await asks.getByRole("button", { name: "Go on, up to 1 token more" }).click();
    await window.getByText("Answer 1").waitFor({ timeout: 30_000 });
    assert.equal(await asks.count(), 0);
    await box.fill("Again");
    await box.press("Enter");
    await asks.getByRole("button", { name: "Stop here" }).click();
    await asks.waitFor({ state: "detached" });
    await window.getByRole("button", { name: "Stop", exact: true }).waitFor({ state: "detached" });
    assert.equal(asked, 2);
  } finally {
    await app.close();
    server.close();
  }
});

test("the agent's commands write only in the project when they are confined", { skip: process.platform !== "darwin" }, async () => {
  const results: string[] = [];
  const outside = join(homedir(), `.devforge-click-${process.pid}`);
  const commands = [{ command: "echo in > in.txt" }, { command: `echo out > '${outside}'` }, { command: "echo served; sleep 30", background: true, timeoutSeconds: 2 }];
  const { server, url } = await model((request) => {
    const told = request.messages.filter((message) => message.role === "tool");
    results.splice(0, results.length, ...told.map((message) => String(message.content)));
    const next = commands[told.length];
    if (!next) return { delta: { role: "assistant", content: "Tried them all." }, finish: "stop" };
    const call = { index: 0, id: `c${told.length}`, type: "function", function: { name: "terminal_command", arguments: JSON.stringify(next) } };
    return { delta: { role: "assistant", tool_calls: [call] }, finish: "tool_calls" };
  });
  const app = await open({ "a.txt": "x\n" }, { settings: { ...settings(url), "ai.sandbox": "project" } });
  const { page } = app;
  try {
    await page.getByRole("button", { name: "AI Agent", exact: true }).click();
    const window = page.getByRole("region", { name: "AI Agent", exact: true });
    const box = window.getByRole("textbox", { name: "Task" });
    await box.fill("Try them");
    await box.press("Enter");
    await window.getByRole("button", { name: /^Approve all/ }).click();
    await window.getByText("Tried them all.").waitFor({ timeout: 30_000 });
    assert.equal(await readFile(join(app.project, "in.txt"), "utf8"), "in\n");
    await assert.rejects(access(outside));
    assert.match(results[1] ?? "", /not permitted[\s\S]*Commands are confined/);
    assert.match(results[2] ?? "", /served/);
  } finally {
    await app.close();
    server.close();
  }
});

test("the agent commits the files it names once that is approved", async () => {
  let result = "";
  const { server, url } = await model((request) => {
    const told = request.messages.find((message) => message.role === "tool");
    if (told) {
      result = String(told.content);
      return { delta: { role: "assistant", content: "Committed it." }, finish: "stop" };
    }
    const input = JSON.stringify({ message: "docs: say more\n\nSo it is clear.", paths: ["a.txt"] });
    return { delta: { role: "assistant", tool_calls: [{ index: 0, id: "c1", type: "function", function: { name: "git_commit", arguments: input } }] }, finish: "tool_calls" };
  });
  const app = await open({ "a.txt": "x\n", "b.txt": "y\n" }, { settings: settings(url), git: true });
  const { page } = app;
  try {
    for (const [key, value] of [["user.name", "Click Test"], ["user.email", "click@example.com"], ["commit.gpgsign", "false"]] as const) {
      execFileSync("git", ["config", key, value], { cwd: app.project });
    }
    writeFileSync(join(app.project, "a.txt"), "x and more\n");
    writeFileSync(join(app.project, "b.txt"), "not this\n");
    await page.getByRole("button", { name: "AI Agent", exact: true }).click();
    const window = page.getByRole("region", { name: "AI Agent", exact: true });
    const box = window.getByRole("textbox", { name: "Task" });
    await box.fill("Commit a.txt");
    await box.press("Enter");
    const approve = window.getByRole("button", { name: "Approve", exact: true });
    await approve.waitFor();
    await approve.click();
    await window.getByText("Committed it.").waitFor({ timeout: 30_000 });
    assert.match(result, /1 file\(s\): a\.txt/);
  } finally {
    await app.close();
    server.close();
  }
});

test("files are dropped on the agent's composer and opened from its answers", async () => {
  let asked = "";
  const { server, url } = await model((request) => {
    asked = JSON.stringify(request.messages);
    return { delta: { role: "assistant", content: "See `src/deep/note.txt:2` and src/deep/note.txt, not `gone.txt`." }, finish: "stop" };
  });
  const app = await open({ "src/deep/note.txt": "one\ntwo\n", "top.txt": "top\n" }, { settings: settings(url) });
  const { page } = app;
  try {
    await page.getByRole("button", { name: "AI Agent", exact: true }).click();
    const window = page.getByRole("region", { name: "AI Agent", exact: true });
    const box = window.getByRole("textbox", { name: "Task" });
    // A slash alone tells what there is, in a project without commands of its own.
    await box.fill("/");
    await window.getByRole("option", { name: "/init" }).waitFor();
    await box.fill("/zzz");
    await window.getByText("No command, skill or agent has this name").waitFor();
    await box.fill("Look at");
    await page.getByRole("treeitem", { name: "src" }).click();
    await page.getByRole("treeitem", { name: "top.txt" }).dragTo(box);
    await page.waitForFunction(() => [...document.querySelectorAll("textarea")].some((t) => t.value === "Look at @file:top.txt "));
    await page.getByRole("treeitem", { name: "src" }).first().dragTo(box);
    await page.waitForFunction(() => [...document.querySelectorAll("textarea")].some((t) => /@file:top.txt @folder:src\S* $/.test(t.value)));
    // From outside the IDE: a text goes along, anything else is said not to.
    const drop = (name: string, bytes: number[]) =>
      box.evaluate(
        (field, [title, content]) => {
          const data = new DataTransfer();
          data.items.add(new File([new Uint8Array(content)], title));
          field.dispatchEvent(new DragEvent("drop", { dataTransfer: data, bubbles: true, cancelable: true }));
        },
        [name, bytes] as const,
      );
    await drop("server.log", [...Buffer.from("boom at 12:30\n")]);
    await drop("other.log", [...Buffer.from("not this\n")]);
    await drop("tool.bin", [255, 0, 1]);
    await page.getByText("Only text files of up to 256 KB can go along").first().waitFor();
    await window.getByRole("button", { name: "Remove other.log" }).click();
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: join(process.env.CLICK_SHOTS, "dropped.png") });
    await box.press("Enter");
    const links = window.getByRole("link");
    await links.nth(1).waitFor({ timeout: 30_000 });
    assert.deepEqual(await links.allInnerTexts(), ["src/deep/note.txt:2", "src/deep/note.txt"]);
    assert.match(asked, /top\.txt/);
    assert.match(asked, /server\.log.*boom at 12:30/);
    assert.doesNotMatch(asked, /not this/);
    assert.equal(await window.getByRole("list", { name: "Files that go along" }).count(), 0);
    await links.first().click();
    await page.getByRole("tab", { name: "note.txt" }).waitFor();
    await window.getByRole("button", { name: "@file:top.txt" }).click();
    await page.getByRole("tab", { name: "top.txt" }).waitFor();
  } finally {
    await app.close();
    server.close();
  }
});

test("the agent looks at a page this computer serves, and is told of its errors", async () => {
  // It draws itself late and asks for something that never comes, as pages being worked on do.
  const site = createServer((request, response) => {
    if (request.url !== "/") return;
    response.setHeader("content-type", "text/html");
    response.end(`<!doctype html><html><head
      <meta charset="utf-8"><title>价格</title></head><body style="background:#0a7;color:#fff;font:48px sans-serif"><p id="p">wait</p><p>价</p>
      <script>setTimeout(() => { p.textContent = "Shop " + innerWidth; console.error("no prices"); }, 500); fetch("/never");</script>`);
  });
  await new Promise<void>((done) => site.listen(0, "127.0.0.1", done));
  const address = `http://127.0.0.1:${(site.address() as AddressInfo).port}/`;
  let seen: Asked | undefined;
  const { server, url } = await model((request) => {
    if (!request.messages.some((message) => message.role === "tool")) {
      const call = { name: "view_page", arguments: JSON.stringify({ url: address, width: 480, height: 320, waitSeconds: 2 }) };
      return { delta: { role: "assistant", tool_calls: [{ index: 0, id: "v", type: "function", function: call }] }, finish: "tool_calls" };
    }
    seen = request;
    return { delta: { role: "assistant", content: "It is green." }, finish: "stop" };
  });
  const app = await open({ "a.txt": "a\n" }, { settings: settings(url) });
  const { page } = app;
  try {
    await page.getByRole("button", { name: "AI Agent", exact: true }).click();
    const window = page.getByRole("region", { name: "AI Agent", exact: true });
    const box = window.getByRole("textbox", { name: "Task" });
    await box.fill("How does the page look?");
    await box.press("Enter");
    await window.getByRole("button", { name: "Approve", exact: true }).click();
    const picture = window.getByRole("img", { name: "What the agent saw" });
    await picture.waitFor({ timeout: 60_000 });
    await window.getByText("It is green.").waitFor({ timeout: 60_000 });
    const drawn = await picture.evaluate((image: HTMLImageElement) => {
      const canvas = document.createElement("canvas");
      const [width, height] = [(canvas.width = image.naturalWidth), (canvas.height = image.naturalHeight)];
      const context = canvas.getContext("2d");
      context?.drawImage(image, 0, 0);
      return { width, height, corner: [...(context?.getImageData(width - 2, height - 2, 1, 1).data ?? [])] };
    });
    assert.deepEqual(drawn, { width: 480, height: 320, corner: [0, 170, 119, 255] });
    const told = JSON.stringify(seen?.messages);
    assert.match(told, /error: no prices/);
    // The tag that swallows the next one leaves the browser guessing: the model hears that first.
    assert.match(told, /THE PAGE IS BROKEN: .+ Write <head>\./);
    assert.match(told, /data:image\/png;base64,/);
    // It is kept with the session.
    await app.reload();
    await window.getByRole("button", { name: "Sessions", exact: true }).click();
    await page.getByRole("option", { name: /How does the page look/ }).click();
    await picture.waitFor();
  } finally {
    await app.close();
    server.close();
    site.closeAllConnections();
    site.close();
  }
});

test("the agent uses a page this computer serves as a user would", async () => {
  const saved: string[] = [];
  const site = createServer((request, response) => {
    if (request.url === "/save") {
      request.on("data", (part: Buffer) => saved.push(part.toString()));
      request.on("end", () => response.end("ok"));
      return;
    }
    response.setHeader("content-type", "text/html");
    response.end(`<body><label>Name <input id="name" value="old"></label>
      <label for="size">Size</label><select id="size"><option>Small</option><option value="l">Large</option></select>
      <label>Day <input type="date" id="day"></label>
      <button id="more">More</button><button>Twin</button><button>Twin</button><div id="late"></div>
      <a href="https://example.com/">Away</a>
      <script>
        let typed = 0;
        document.getElementById("name").addEventListener("input", () => typed++);
        more.onclick = () => setTimeout(() => { late.innerHTML = "<button id=save>Save</button>"; save.onclick = async () => {
          const [name, size, day] = ["name", "size", "day"].map((id) => document.getElementById(id).value);
          await fetch("/save", { method: "POST", body: [name, size, day, typed > 0].join("|") });
          late.textContent = "Saved"; console.log("saved it"); } }, 800);
      </script>`);
  });
  await new Promise<void>((done) => site.listen(0, "127.0.0.1", done));
  const address = `http://127.0.0.1:${(site.address() as AddressInfo).port}/`;
  const rounds = [
    [
      { action: "fill", target: "Name", text: "Ada “L” 你好" },
      { action: "select", target: "Size", text: "Large" },
      { action: "fill", target: "Day", text: "2026-12-24" },
      { action: "click", target: "More" },
      { action: "click", target: "save" },
    ],
    [{ action: "click", target: "Twin" }, { action: "press", text: "Enter" }],
    [{ action: "click", target: "Away" }, { action: "press", text: "Enter" }],
  ];
  const told: string[] = [];
  const { server, url } = await model((request) => {
    const results = request.messages.filter((message) => message.role === "tool");
    if (results.length > told.length) told.push(JSON.stringify(results.at(-1)));
    const steps = rounds[results.length];
    if (!steps) return { delta: { role: "assistant", content: "It works." }, finish: "stop" };
    const call = { name: "view_page", arguments: JSON.stringify({ url: address, waitSeconds: 2, steps }) };
    return { delta: { role: "assistant", tool_calls: [{ index: 0, id: `u${results.length}`, type: "function", function: call }] }, finish: "tool_calls" };
  });
  // The page the last link names is not to be reached: the sandbox keeps the browser offline.
  const app = await open({ "a.txt": "a\n" }, { settings: { ...settings(url), "ai.sandbox": "offline" } });
  const { page } = app;
  try {
    await page.getByRole("button", { name: "AI Agent", exact: true }).click();
    const window = page.getByRole("region", { name: "AI Agent", exact: true });
    const box = window.getByRole("textbox", { name: "Task" });
    await box.fill("Does saving work?");
    await box.press("Enter");
    for (let i = 0; i < rounds.length; i++) {
      await window.getByRole("button", { name: "Approve", exact: true }).click({ timeout: 60_000 });
      if (i === 0 && process.env.CLICK_SHOTS) await page.screenshot({ path: join(process.env.CLICK_SHOTS, "agent-steps.png") });
      await window.getByRole("img", { name: "What the agent saw" }).nth(i).waitFor({ timeout: 60_000 });
    }
    await window.getByText("It works.").waitFor({ timeout: 60_000 });
    assert.deepEqual(saved, ["Ada “L” 你好|l|2026-12-24|true"]);
    assert.match(told[0] ?? "", /5\. click .*save.*: done/);
    assert.match(told[0] ?? "", /log: saved it/);
    assert.match(told[0] ?? "", /textbox .*Name.* = /);
    assert.match(told[1] ?? "", /1\. click .*Twin.*: not done: 2 elements have that name/);
    assert.match(told[1] ?? "", /The 1 steps after it were not tried/);
    assert.match(told[2] ?? "", /not of this computer/);
    assert.doesNotMatch(told[2] ?? "", /2\. press/);
  } finally {
    await app.close();
    server.close();
    site.closeAllConnections();
    site.close();
  }
});

test("a task shows how long it runs, how full the context is and its trace", async () => {
  const { server, url } = await model(async ({ messages }) => {
    if (messages.some((message) => message.role === "tool")) {
      await new Promise((done) => setTimeout(done, 2500));
      return { delta: { role: "assistant", content: "Both read." }, finish: "stop" };
    }
    const read = (index: number, path: string) => ({ index, id: `call_${index}`, type: "function", function: { name: "read_file", arguments: JSON.stringify({ path }) } });
    return { delta: { role: "assistant", tool_calls: [read(0, "a.txt"), read(1, "b.txt")] }, finish: "tool_calls" };
  });
  const route = settings(url)["ai.roles"].agent;
  const app = await open({ "a.txt": "a\n", "b.txt": "b\n" }, { settings: { ...settings(url), "ai.contextSizes": { [`${route.provider} ${route.model}`]: 20000 } } });
  const { page } = app;
  try {
    await page.getByRole("button", { name: "AI Agent", exact: true }).click();
    const window = page.getByRole("region", { name: "AI Agent", exact: true });
    await window.getByRole("textbox", { name: "Task" }).fill("Read both");
    await window.getByRole("button", { name: "Start", exact: true }).click();
    await window.getByText(/^Working…[12]s$/).waitFor({ timeout: 30_000 });
    await window.getByText("Both read.").waitFor({ timeout: 30_000 });
    await window.getByText("Context: 1.3K of 20K").waitFor();

    await window.getByRole("button", { name: "Trace", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "Trace" });
    await dialog.getByText(/2 requests, .* 2 calls/).waitFor();
    assert.equal(await dialog.getByRole("listitem").count(), 4);
    if (process.env["CLICK_SHOTS"]) await page.screenshot({ path: join(process.env["CLICK_SHOTS"], "ai-trace.png") });
    await dialog.getByRole("button", { name: "Close" }).click();

    await window.getByText("Context: 1.3K of 20K").click();
    const size = page.getByRole("textbox", { name: "Context size of models" });
    await size.waitFor({ timeout: 30_000 });
    assert.equal(await size.inputValue(), "20000");
    await size.fill("5k");
    await page.getByText("A number of at least 16k").waitFor();
    if (process.env["CLICK_SHOTS"]) await page.screenshot({ path: join(process.env["CLICK_SHOTS"], "ai-context.png") });
    // What is chosen counts at once, not only for the next task.
    await size.fill("2m");
    const settingsDialog = page.getByRole("dialog", { name: "Settings" });
    await settingsDialog.locator("div.border-b", { hasText: "ai.contextSizes" }).getByRole("button", { name: "Save" }).click();
    await settingsDialog.getByRole("button", { name: "Close" }).first().click();
    await settingsDialog.waitFor({ state: "hidden" });
    await window.getByText("Context: 1.3K of 2M").waitFor();
  } finally {
    await app.close();
    server.close();
  }
});

test("the agent asks the user, who chooses, writes or skips", async () => {
  const ask = {
    questions: [
      { question: "Which color?", options: [{ label: "Red", description: "Warm" }, { label: "Blue" }] },
      { question: "Which files?", multiple: true, options: [{ label: "note.txt" }, { label: "other.txt" }] },
      { question: "Anything else?", options: [] },
    ],
  };
  let told = "";
  const { server, url } = await model(({ messages }) => {
    const answer = messages.find((message) => message.role === "tool");
    if (answer) {
      told = String(answer.content);
      return { delta: { role: "assistant", content: "Thank you." }, finish: "stop" };
    }
    return {
      delta: { role: "assistant", tool_calls: [{ index: 0, id: "call_1", type: "function", function: { name: "ask_user", arguments: JSON.stringify(ask) } }] },
      finish: "tool_calls",
    };
  });
  const app = await open({ "note.txt": "hello\n" }, { settings: settings(url) });
  const { page } = app;
  try {
    await page.getByRole("button", { name: "AI Agent", exact: true }).click();
    const window = page.getByRole("region", { name: "AI Agent", exact: true });
    await window.getByRole("textbox", { name: "Task" }).fill("Paint it");
    await window.getByRole("button", { name: "Start", exact: true }).click();
    const card = window.getByRole("group", { name: "Questions of the agent" });
    const send = card.getByRole("button", { name: "Answer", exact: true });
    await send.waitFor({ timeout: 30_000 });
    assert.equal(await send.isDisabled(), true);
    // Words of one's own take the place of the one choice.
    await card.getByRole("radio", { name: "Red" }).click();
    await card.getByRole("textbox", { name: "Your own answer to: Which color?" }).fill("Green");
    assert.equal(await card.getByRole("radio", { name: "Red" }).getAttribute("aria-checked"), "false");
    await card.getByRole("checkbox", { name: "note.txt" }).click();
    await card.getByRole("checkbox", { name: "other.txt" }).click();
    await send.click();
    await window.getByText("Thank you.").waitFor({ timeout: 30_000 });
    assert.deepEqual(JSON.parse(told), [
      { question: "Which color?", answers: ["Green"] },
      { question: "Which files?", answers: ["note.txt", "other.txt"] },
      { question: "Anything else?", skipped: true },
    ]);
    await window.getByText("note.txt, other.txt").waitFor();
    await window.getByText("Skipped: the agent decides").waitFor();
  } finally {
    await app.close();
    server.close();
  }
});

test("a command of the user's holds a message back and adds to another", async () => {
  let heard = "";
  const { server, url } = await model((request) => {
    heard = JSON.stringify(request.messages);
    return { delta: { role: "assistant", content: "Fine." }, finish: "stop" };
  });
  const hooks = [
    { when: "start", command: "echo ticket 12 is open" },
    { when: "prompt", command: "grep -q secret && { echo no secrets here; exit 1; }; exit 0" },
  ];
  const app = await open({ "a.txt": "x\n" }, { settings: { ...settings(url), "ai.hooks": hooks } });
  const { page } = app;
  try {
    app.allow(/ai.message-held/);
    await page.getByRole("button", { name: "AI Agent", exact: true }).click();
    const window = page.getByRole("region", { name: "AI Agent", exact: true });
    const box = window.getByRole("textbox", { name: "Task" });
    await box.fill("Print the secret");
    await box.press("Enter");
    await page.getByText(/kept this message from being sent.*no secrets here/).first().waitFor({ timeout: 30_000 });
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: join(process.env.CLICK_SHOTS, "hook-held-message.png") });
    assert.equal(await box.inputValue(), "Print the secret");
    assert.equal(heard, "");
    await box.fill("Say hello");
    await box.press("Enter");
    await window.getByText("Fine.").waitFor({ timeout: 30_000 });
    assert.match(heard, /ticket 12 is open/);
    // It is no word of the user's.
    assert.equal(await window.getByText(/background, not a task/).count(), 0);
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: join(process.env.CLICK_SHOTS, "hook-start.png") });
  } finally {
    await app.close();
    server.close();
  }
});
