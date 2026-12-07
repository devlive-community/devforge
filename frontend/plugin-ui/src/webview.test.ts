import assert from "node:assert/strict";
import { test } from "node:test";

import { CHANNEL, MAX_PENDING, WebviewBridge, parseFrameMessage, themeVariables, type HostMessage } from "./webview.ts";

test("accepts only well formed bridge messages", () => {
  assert.deepEqual(parseFrameMessage({ channel: CHANNEL, kind: "ready" }), { kind: "ready" });
  assert.deepEqual(parseFrameMessage({ channel: CHANNEL, kind: "run", id: 3, command: "maven.reload" }), {
    kind: "run",
    id: 3,
    command: "maven.reload",
    args: null,
  });
  for (const bad of [
    null,
    "run",
    { kind: "run", id: 1, command: "x" },
    { channel: CHANNEL, kind: "run", id: "1", command: "x" },
    { channel: CHANNEL, kind: "run", id: 1.5, command: "x" },
    { channel: CHANNEL, kind: "run", id: 1, command: "bad command!" },
    { channel: CHANNEL, kind: "eval", code: "x" },
  ]) {
    assert.equal(parseFrameMessage(bad), null, JSON.stringify(bad));
  }
});

test("runs commands and answers with results or error codes", async () => {
  const posted: HostMessage[] = [];
  let ready = 0;
  const bridge = new WebviewBridge({
    post: (m) => posted.push(m),
    run: async (command, args) => {
      if (command === "fails") throw { error: { code: "command.not-owned" } };
      return { command, args };
    },
    onReady: () => {
      ready += 1;
    },
  });
  bridge.handle({ channel: CHANNEL, kind: "ready" });
  bridge.handle({ channel: CHANNEL, kind: "run", id: 1, command: "ok", args: [1] });
  bridge.handle({ channel: CHANNEL, kind: "run", id: 2, command: "fails" });
  await new Promise((resolve) => setTimeout(resolve, 0));
  assert.equal(ready, 1);
  assert.deepEqual(posted, [
    { channel: CHANNEL, kind: "result", id: 1, ok: true, value: { command: "ok", args: [1] } },
    { channel: CHANNEL, kind: "result", id: 2, ok: false, error: { code: "command.not-owned" } },
  ]);
});

test("refuses commands beyond the limit while others wait", async () => {
  const posted: HostMessage[] = [];
  let release: () => void = () => {};
  const gate = new Promise<void>((resolve) => {
    release = resolve;
  });
  const bridge = new WebviewBridge({ post: (m) => posted.push(m), run: () => gate, onReady: () => {} });
  for (let id = 0; id <= MAX_PENDING; id += 1) bridge.handle({ channel: CHANNEL, kind: "run", id, command: "slow" });
  assert.deepEqual(posted, [{ channel: CHANNEL, kind: "result", id: MAX_PENDING, ok: false, error: { code: "webview.busy" } }]);
  release();
  await new Promise((resolve) => setTimeout(resolve, 0));
  assert.equal(posted.length, MAX_PENDING + 1);
});

test("collects the design variables", () => {
  const values: Record<string, string> = { "--df-fg": " #111 ", color: "red", "--df-bg": "#fff", "--other": "1" };
  const names = Object.keys(values);
  const style = { length: names.length, item: (i: number) => names[i] as string, getPropertyValue: (n: string) => values[n] as string };
  assert.deepEqual(themeVariables(style), { "--df-fg": "#111", "--df-bg": "#fff" });
});
