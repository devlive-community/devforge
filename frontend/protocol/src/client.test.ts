import { deepEqual, equal, ok, rejects } from "node:assert/strict";
import { test } from "node:test";

import { DfpClient, RequestFailed, splitBulk, type InboundFrame, type Transport } from "./client.ts";
import type { DfpError, Message } from "./generated.ts";

/** A fake core: answers the handshake, then whatever the test scripts. */
class FakeCore implements Transport {
  receive: (frame: InboundFrame) => void = () => {};
  sent: Message[] = [];
  failSends = false;
  reply: (message: Message) => void = () => {};

  async connect(receive: (frame: InboundFrame) => void): Promise<void> {
    this.receive = receive;
  }

  async send(text: string): Promise<void> {
    if (this.failSends) throw { code: "protocol.transport.closed" };
    const message = JSON.parse(text) as Message;
    this.sent.push(message);
    if (message.type === "request" && message.method === "session/initialize") {
      queueMicrotask(() =>
        this.receive({
          type: "response",
          id: message.id,
          result: { protocolVersion: "1.0", serverVersion: "0.1.0", sessionId: "s1", capabilities: [] },
        }),
      );
      return;
    }
    queueMicrotask(() => this.reply(message));
  }
}

/** The core's error behind a rejected request. */
function failure(error: unknown): DfpError {
  if (!(error instanceof RequestFailed)) throw new Error(`not a RequestFailed: ${String(error)}`);
  return error.error;
}

const hello = { clientName: "test", clientVersion: "0", locale: "en" };

function bulk(id: number, bytes: number[]): ArrayBuffer {
  const buffer = new ArrayBuffer(8 + bytes.length);
  new DataView(buffer).setBigUint64(0, BigInt(id), false);
  new Uint8Array(buffer, 8).set(bytes);
  return buffer;
}

test("handshakes with the protocol version", async () => {
  const core = new FakeCore();
  const client = await DfpClient.connect(core, hello);
  equal(client.server.sessionId, "s1");
  deepEqual(core.sent[0], {
    type: "request",
    id: 1,
    method: "session/initialize",
    params: { ...hello, protocolVersion: "1.0" },
  });
});

test("correlates responses, chunks and bulk bytes with their request", async () => {
  const core = new FakeCore();
  const client = await DfpClient.connect(core, hello);
  core.reply = (message) => {
    if (message.type !== "request") return;
    core.receive({ type: "stream", id: message.id, seq: 0, chunk: "a", done: false });
    core.receive(bulk(message.id, [7, 8]));
    core.receive(bulk(999, [1]));
    core.receive({ type: "response", id: message.id, result: { ok: true } });
  };
  const chunks: unknown[] = [];
  const bytes: number[][] = [];
  const result = await client.request("test/run", null, {
    onChunk: (chunk) => chunks.push(chunk),
    onBytes: (data) => bytes.push([...data]),
  });
  deepEqual(result, { ok: true });
  deepEqual(chunks, ["a"]);
  deepEqual(bytes, [[7, 8]]);
});

test("rejects with the core's error code", async () => {
  const core = new FakeCore();
  const client = await DfpClient.connect(core, hello);
  core.reply = (message) => {
    if (message.type === "request") {
      core.receive({ type: "response", id: message.id, error: { code: "test.failed", params: { n: 1 } } });
    }
  };
  await rejects(client.request("test/fail"), (error: unknown) => {
    deepEqual(failure(error), { code: "test.failed", params: { n: 1 } });
    return true;
  });
});

test("aborting sends cancel and waits for the final answer", async () => {
  const core = new FakeCore();
  const client = await DfpClient.connect(core, hello);
  const controller = new AbortController();
  core.reply = (message) => {
    if (message.type === "request") controller.abort();
    if (message.type === "cancel") {
      core.receive({ type: "response", id: message.id, error: { code: "cancelled" } });
    }
  };
  await rejects(client.request("test/slow", null, { signal: controller.signal }), (error: unknown) => {
    equal(failure(error).code, "cancelled");
    return true;
  });
  ok(core.sent.some((message) => message.type === "cancel"));
});

test("delivers notifications to subscribers until they unsubscribe", async () => {
  const core = new FakeCore();
  const client = await DfpClient.connect(core, hello);
  const seen: unknown[] = [];
  const stop = client.subscribe("test/changed", (params) => seen.push(params));
  core.receive({ type: "notification", method: "test/changed", params: 1 });
  core.receive({ type: "notification", method: "test/other", params: 2 });
  stop();
  core.receive({ type: "notification", method: "test/changed", params: 3 });
  deepEqual(seen, [1]);
});

test("refuses requests from the core and fails on a broken transport", async () => {
  const core = new FakeCore();
  const client = await DfpClient.connect(core, hello);
  core.receive({ type: "request", id: 5, method: "ui/ask", params: null });
  await new Promise((resolve) => setTimeout(resolve, 0));
  deepEqual(core.sent.at(-1), {
    type: "response",
    id: 5,
    error: { code: "protocol.method.not-found", params: { method: "ui/ask" } },
  });

  core.failSends = true;
  await rejects(client.request("test/any"), (error: unknown) => {
    equal(failure(error).code, "protocol.transport.closed");
    return true;
  });
});

test("close fails waiting requests", async () => {
  const core = new FakeCore();
  const client = await DfpClient.connect(core, hello);
  const waiting = client.request("test/never");
  client.close();
  await rejects(waiting, RequestFailed);
});

test("a failure reads as { code, params }, as plugins are promised", () => {
  const { code, params } = new RequestFailed({ code: "git.failed", params: { reason: "no" } });
  deepEqual({ code, params }, { code: "git.failed", params: { reason: "no" } });
});

test("splits bulk frames", () => {
  deepEqual(
    (({ id, bytes }) => ({ id, bytes: [...bytes] }))(splitBulk(bulk(258, [1, 2]))!),
    { id: 258, bytes: [1, 2] },
  );
  equal(splitBulk(new ArrayBuffer(3)), undefined);
});
