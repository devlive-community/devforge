// The chat and the agent, answered by a model of the test's own on this computer.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { type IncomingMessage, type Server, createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { join } from "node:path";
import { test } from "node:test";

import { open } from "./app.ts";

interface Asked {
  messages: { role: string; content: unknown }[];
  tools?: unknown[];
}

async function read(request: IncomingMessage): Promise<string> {
  let text = "";
  for await (const part of request) text += String(part);
  return text;
}

/** A service speaking the OpenAI protocol whose answers `reply` gives, as the `delta` of a choice. */
async function model(reply: (asked: Asked) => { delta: object; finish: string }): Promise<{ server: Server; url: string }> {
  const server = createServer((request, response) => {
    void read(request).then((body) => {
      if (request.method === "GET") {
        response.setHeader("content-type", "application/json");
        response.end(JSON.stringify({ object: "list", data: [{ id: "tiny", object: "model" }] }));
        return;
      }
      const { delta, finish } = reply(JSON.parse(body) as Asked);
      response.setHeader("content-type", "text/event-stream");
      for (const choice of [{ index: 0, delta }, { index: 0, delta: {}, finish_reason: finish }]) {
        response.write(`data: ${JSON.stringify({ id: "1", object: "chat.completion.chunk", model: "tiny", choices: [choice] })}\n\n`);
      }
      response.end("data: [DONE]\n\n");
    });
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  return { server, url: `http://127.0.0.1:${(server.address() as AddressInfo).port}/v1` };
}

const settings = (url: string) => {
  const route = { provider: "org.devlive.devforge.ai-openai-compatible.local", model: "tiny" };
  return { "ai-openai-compatible.localUrl": url, "ai.roles": { chat: route, agent: route } };
};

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
