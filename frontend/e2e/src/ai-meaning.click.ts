// Searching the project by meaning: the user names an embedding model in the settings, and the
// agent finds code by what it does with it.
import assert from "node:assert/strict";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { test } from "node:test";

import { choose, open } from "./app.ts";
import { type Asked, model, settings } from "./model.ts";

/** A service that makes vectors only: how often a text says some words. It lists no models. */
async function vectors() {
  const got: { model: string; input: string[] }[] = [];
  const server = createServer((request, response) => {
    let body = "";
    request.on("data", (part) => (body += String(part)));
    request.on("end", () => {
      response.setHeader("content-type", "application/json");
      if (!request.url?.endsWith("/embeddings")) {
        response.end(JSON.stringify({ data: [] }));
        return;
      }
      const asked = JSON.parse(body) as { model: string; input: string[] };
      got.push(asked);
      const data = asked.input.map((text, index) => ({ index, embedding: ["cost", "network", "e"].map((word) => text.split(word).length - 1) }));
      response.end(JSON.stringify({ data, usage: { total_tokens: 9 } }));
    });
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  return { server, got, url: `http://127.0.0.1:${(server.address() as AddressInfo).port}/v1` };
}

const text = (content: unknown) => (typeof content === "string" ? content : JSON.stringify(content));

test("the agent finds code by its meaning once the user names a model for it", async () => {
  const embeddings = await vectors();
  let offered: string[] = [];
  let answered = "";
  const { server, url } = await model(({ messages, tools }: Asked) => {
    offered = (tools ?? []).map((tool) => (tool as { function: { name: string } }).function.name);
    const last = messages.at(-1);
    if (last?.role === "tool") {
      answered = text(last.content);
      return { delta: { role: "assistant", content: "It is in orders.js." }, finish: "stop" };
    }
    const call = { index: 0, id: "c1", type: "function", function: { name: "search_meaning", arguments: JSON.stringify({ query: "what an order will cost", limit: 1 }) } };
    return { delta: { role: "assistant", content: null, tool_calls: [call] }, finish: "tool_calls" };
  });
  const app = await open(
    { "src/orders.js": "// the cost of all lines, cost by cost\nexport const total = 1;\n", "src/net.js": "// the network, over the network\nexport const get = 2;\n" },
    { settings: { ...settings(url), "ai-openai-compatible.embeddingsUrl": embeddings.url } },
  );
  const { page } = app;
  const shot = async (name: string) => {
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: `${process.env.CLICK_SHOTS}/meaning-${name}.png` });
  };
  try {
    await choose(page, "File", "Settings…");
    const dialog = page.getByRole("dialog", { name: "Settings" });
    await dialog.getByRole("navigation").getByRole("button", { name: "AI", exact: true }).click();
    const row = dialog.getByRole("group", { name: "Search by meaning" });
    await row.getByRole("combobox").first().click();
    await page.getByRole("option", { name: "Embedding service" }).click();
    await row.getByRole("combobox", { name: "Search by meaning: Model" }).click();
    await page.getByRole("option", { name: "Other…" }).click();
    await row.getByRole("textbox", { name: "Model name" }).fill("bge-m3");
    await page.keyboard.press("Enter");
    await row.getByRole("combobox", { name: "Search by meaning: Model" }).getByText("bge-m3").waitFor();
    await row.scrollIntoViewIfNeeded();
    await shot("settings");
    await dialog.getByRole("button", { name: "Close" }).first().click();

    await page.getByRole("button", { name: "AI Agent", exact: true }).click();
    await page.getByPlaceholder(/Describe a task/).fill("Where is the cost made?");
    await page.getByRole("button", { name: "Start", exact: true }).click();
    await page.getByText("It is in orders.js.").waitFor();
    await shot("agent");
    assert.ok(offered.includes("search_meaning"));
    assert.match(answered, /## src\/orders\.js:1-2/);
    assert.doesNotMatch(answered, /net\.js/);
    assert.deepEqual([...new Set(embeddings.got.map((asked) => asked.model))], ["bge-m3"]);
    assert.equal(embeddings.got.flatMap((asked) => asked.input).length, 3, "two files and the question");
  } finally {
    await app.close();
    server.close();
    embeddings.server.close();
  }
});
