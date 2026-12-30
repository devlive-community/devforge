// An MCP server of the test's own over HTTP, which wants its users signed in.
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { existsSync, readFileSync } from "node:fs";
import { type IncomingMessage, createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { join } from "node:path";
import { test } from "node:test";

import { open } from "./app.ts";
import { model, settings } from "./model.ts";

async function read(request: IncomingMessage): Promise<string> {
  let text = "";
  for await (const part of request) text += String(part);
  return text;
}

/** The server and, at the same address, who signs its users in. */
async function safe() {
  let challenge: string | null = null;
  let self = "";
  const offers: Record<string, unknown> = {
    initialize: { serverInfo: { name: "Notes" }, capabilities: { tools: {}, resources: {}, prompts: {} } },
    "tools/list": { tools: [{ name: "find_note", inputSchema: { type: "object" } }] },
    "resources/list": { resources: [{ uri: "note://plan", name: "plan", title: "The plan" }] },
    "resources/read": { contents: [{ uri: "note://plan", text: "Ship on Friday" }] },
    "prompts/list": { prompts: [{ name: "summary", description: "Sums a note up", arguments: [{ name: "note", required: true }] }] },
    "prompts/get": { messages: [{ role: "user", content: { type: "text", text: "Sum the note up in one line" } }] },
  };
  const server = createServer((request, response) => {
    void read(request).then((body) => {
      const { pathname, searchParams } = new URL(request.url ?? "/", self);
      const json = (value: unknown, status = 200) => {
        response.writeHead(status, { "content-type": "application/json" });
        response.end(JSON.stringify(value));
      };
      if (pathname === "/mcp") {
        if (request.headers.authorization !== "Bearer good") {
          response.writeHead(401, { "www-authenticate": `Bearer resource_metadata="${self}/meta"` });
          return response.end();
        }
        const { id, method } = JSON.parse(body) as { id?: number; method: string };
        return json({ jsonrpc: "2.0", id, result: offers[method] ?? {} });
      }
      if (pathname === "/meta") return json({ resource: `${self}/mcp`, authorization_servers: [self] });
      if (pathname === "/.well-known/oauth-authorization-server") {
        return json({
          issuer: self,
          authorization_endpoint: `${self}/authorize`,
          token_endpoint: `${self}/token`,
          registration_endpoint: `${self}/register`,
          code_challenge_methods_supported: ["S256"],
        });
      }
      if (pathname === "/register") return json({ client_id: "devforge" }, 201);
      if (pathname === "/authorize") {
        challenge = searchParams.get("code_challenge");
        const back = new URL(searchParams.get("redirect_uri") ?? "");
        back.search = new URLSearchParams({ code: "c", state: searchParams.get("state") ?? "" }).toString();
        response.writeHead(302, { location: back.href });
        return response.end();
      }
      if (pathname === "/token") {
        const verifier = new URLSearchParams(body).get("code_verifier") ?? "";
        const right = createHash("sha256").update(verifier).digest("base64url") === challenge;
        return right ? json({ access_token: "good", token_type: "Bearer" }) : json({ error: "invalid_grant" }, 400);
      }
      return json({}, 404);
    });
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  self = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
  return { server, url: `${self}/mcp` };
}

test("a server is signed in to, and what it offers goes into a task", async () => {
  const notes = await safe();
  let asked = "";
  const { server, url } = await model(({ messages }) => {
    asked = JSON.stringify(messages);
    return { delta: { role: "assistant", content: "Friday it is." }, finish: "stop" };
  });
  const app = await open({ "a.txt": "a\n" }, { settings: { ...settings(url), "ai.mcpServers": { notes: { url: notes.url } } } });
  const { page } = app;
  try {
    await page.getByRole("button", { name: "AI Agent", exact: true }).click();
    const window = page.getByRole("region", { name: "AI Agent", exact: true });
    await window.getByRole("button", { name: "MCP servers", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "MCP servers" });
    await dialog.getByRole("button", { name: "Connect all" }).click();
    await dialog.getByText("Sign-in needed").waitFor();
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: join(process.env.CLICK_SHOTS, "mcp-sign-in.png") });

    // One stopped changes nothing.
    const opened = join(app.project, "..", "home", "opened-url.txt");
    await dialog.getByRole("button", { name: "Sign in", exact: true }).click();
    for (const end = Date.now() + 10_000; !existsSync(opened); await page.waitForTimeout(50)) assert.ok(Date.now() < end, "no browser was opened");
    await dialog.getByRole("status").getByRole("button", { name: "Cancel" }).click();
    await dialog.getByText("Sign-in needed").waitFor();
    const before = readFileSync(opened, "utf8");

    await dialog.getByRole("button", { name: "Sign in", exact: true }).click();
    await dialog.getByText("Sign in to notes in your browser…").waitFor();
    for (const end = Date.now() + 10_000; readFileSync(opened, "utf8") === before; await page.waitForTimeout(50)) assert.ok(Date.now() < end, "no browser was opened again");
    // The user's browser.
    const last = await fetch(readFileSync(opened, "utf8"));
    assert.match(await last.text(), /You are signed in/);
    await dialog.getByText("Connected, 1 tool").waitFor();
    await dialog.getByText("1 resource · 1 prompt · find_note").waitFor();
    await dialog.getByRole("button", { name: "Sign out" }).waitFor();
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: join(process.env.CLICK_SHOTS, "mcp-signed-in.png") });
    await dialog.getByRole("button", { name: "Close", exact: true }).click();

    const task = window.getByRole("textbox", { name: "Task" });
    await task.click();
    await page.keyboard.type("/sum");
    await page.getByRole("option", { name: /notes:summary/ }).click();
    await page.keyboard.type("plan @resource:");
    await page.getByRole("option", { name: /The plan/ }).click();
    assert.equal((await task.inputValue()).trim(), "/notes:summary plan @resource:notes:note://plan");
    await window.getByRole("button", { name: "Start", exact: true }).click();
    await window.getByText("Friday it is.").waitFor({ timeout: 30_000 });
    assert.match(asked, /Ship on Friday/);
    assert.match(asked, /Sum the note up in one line/);

    await window.getByRole("button", { name: "MCP servers", exact: true }).click();
    await dialog.getByRole("button", { name: "Sign out" }).click();
    await dialog.getByText("Sign-in needed").waitFor();
  } finally {
    await app.close();
    server.close();
    notes.server.close();
  }
});

test("tools of a server are looked up when they are needed", async () => {
  const called: unknown[] = [];
  const shop = createServer((request, response) => {
    void read(request).then((body) => {
      const { id, method, params } = JSON.parse(body) as { id?: number; method: string; params?: { name: string; arguments: unknown } };
      if (method === "tools/call") called.push(params);
      const results: Record<string, unknown> = {
        initialize: { serverInfo: { name: "Shop" }, capabilities: { tools: {} } },
        "tools/list": {
          tools: [
            { name: "order_get", description: "Reads one order of the shop.", inputSchema: { type: "object", properties: { id: { type: "string" } }, required: ["id"] } },
            { name: "order_list", description: "Lists the orders of the shop.", inputSchema: { type: "object" } },
          ],
        },
        "tools/call": { content: [{ type: "text", text: "Order 7: two teapots" }] },
      };
      response.setHeader("content-type", "application/json");
      response.end(JSON.stringify({ jsonrpc: "2.0", id, result: results[method] ?? {} }));
    });
  });
  await new Promise<void>((done) => shop.listen(0, "127.0.0.1", done));
  const offered: string[] = [];
  const call = (id: string, name: string, input: unknown) => ({
    delta: { role: "assistant", tool_calls: [{ index: 0, id, type: "function", function: { name, arguments: JSON.stringify(input) } }] },
    finish: "tool_calls",
  });
  const { server, url } = await model(({ messages, tools }) => {
    offered.push(JSON.stringify(tools));
    const results = messages.filter((message) => message.role === "tool").length;
    if (results === 0) return call("1", "find_tools", { query: "read an order" });
    if (results === 1) return call("2", "use_tool", { name: "mcp__shop__order_get", input: { id: "7" } });
    return { delta: { role: "assistant", content: "Two teapots." }, finish: "stop" };
  });
  const mcp = { shop: { url: `http://127.0.0.1:${(shop.address() as AddressInfo).port}/mcp` } };
  const app = await open({ "a.txt": "a\n" }, { settings: { ...settings(url), "ai.mcpServers": mcp, "ai.toolsOnDemand": "always", "ai.agentMode": "edit" } });
  const { page } = app;
  try {
    await page.getByRole("button", { name: "AI Agent", exact: true }).click();
    const window = page.getByRole("region", { name: "AI Agent", exact: true });
    await window.getByRole("textbox", { name: "Task" }).fill("What is in order 7?");
    await window.getByRole("button", { name: "Start", exact: true }).click();
    // It is asked about as the tool it is.
    const approve = window.getByRole("button", { name: "Approve", exact: true });
    await approve.waitFor({ timeout: 30_000 });
    await window.getByText("mcp__shop__order_get", { exact: true }).waitFor();
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: join(process.env.CLICK_SHOTS, "mcp-on-demand.png") });
    await approve.click();
    await window.getByText("Two teapots.").waitFor({ timeout: 30_000 });
    assert.deepEqual(called, [{ name: "order_get", arguments: { id: "7" } }]);
    assert.match(offered[0] ?? "", /mcp__shop__order_get/);
    assert.doesNotMatch(offered[0] ?? "", /Reads one order/);
    assert.equal(offered[0], offered[2]);
    assert.equal(await window.getByText("use_tool", { exact: true }).count(), 0);
  } finally {
    await app.close();
    server.close();
    shop.close();
  }
});
