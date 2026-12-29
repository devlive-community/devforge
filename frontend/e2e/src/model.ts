// A model of a test's own on this computer, which answers what the test says.
import { type IncomingMessage, type Server, createServer } from "node:http";
import type { AddressInfo } from "node:net";

export interface Asked {
  model: string;
  messages: { role: string; content: unknown }[];
  tools?: unknown[];
}

async function read(request: IncomingMessage): Promise<string> {
  let text = "";
  for await (const part of request) text += String(part);
  return text;
}

/** `slowly` sends this many more pieces of text after `delta`, one every 100 ms; `cached` says how many
 * of the 1234 tokens sent came from the cache. */
export type Reply = { delta: object; finish: string; slowly?: number; cached?: number };

/** A service speaking the OpenAI protocol whose answers `reply` gives, as the `delta` of a choice. */
export async function model(reply: (asked: Asked) => Reply | Promise<Reply>): Promise<{ server: Server; url: string }> {
  const server = createServer((request, response) => {
    void read(request).then(async (body) => {
      if (request.method === "GET") {
        response.setHeader("content-type", "application/json");
        response.end(JSON.stringify({ object: "list", data: ["tiny", "other"].map((id) => ({ id, object: "model" })) }));
        return;
      }
      const { delta, finish, slowly = 0, cached } = await reply(JSON.parse(body) as Asked);
      response.setHeader("content-type", "text/event-stream");
      const more = Array.from({ length: slowly }, () => ({ index: 0, delta: { content: " and more" } }));
      for (const choice of [{ index: 0, delta }, ...more, { index: 0, delta: {}, finish_reason: finish }]) {
        if (more.includes(choice as never)) await new Promise((done) => setTimeout(done, 100));
        response.write(`data: ${JSON.stringify({ id: "1", object: "chat.completion.chunk", model: "tiny", choices: [choice] })}\n\n`);
      }
      response.write(`data: ${JSON.stringify({ id: "1", object: "chat.completion.chunk", choices: [], usage: { prompt_tokens: 1234, completion_tokens: 30, ...(cached === undefined ? {} : { prompt_tokens_details: { cached_tokens: cached } }) } })}\n\n`);
      response.end("data: [DONE]\n\n");
    });
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  return { server, url: `http://127.0.0.1:${(server.address() as AddressInfo).port}/v1` };
}

/** The settings that have the chat and the agent ask the model at `url`. */
export const settings = (url: string) => {
  const route = { provider: "org.devlive.devforge.ai-openai-compatible.local", model: "tiny" };
  return { "ai-openai-compatible.localUrl": url, "ai.roles": { chat: route, agent: route } };
};
