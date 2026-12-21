import assert from "node:assert/strict";
import { test } from "node:test";

import { applyUpdate, settle, type Item } from "./acpModel.ts";

test("chunks join into messages, and a new message id starts another", () => {
  let items: Item[] = [{ kind: "user", text: "go" }];
  items = applyUpdate(items, { sessionUpdate: "agent_thought_chunk", content: { type: "text", text: "hm" } });
  items = applyUpdate(items, { sessionUpdate: "agent_message_chunk", messageId: "a", content: { type: "text", text: "Hel" } });
  items = applyUpdate(items, { sessionUpdate: "agent_message_chunk", messageId: "a", content: { type: "text", text: "lo" } });
  items = applyUpdate(items, { sessionUpdate: "agent_message_chunk", messageId: "b", content: { type: "image" } });
  assert.deepEqual(
    items.map((i) => (i.kind === "message" ? `${i.thought ? "~" : ""}${i.text}` : i.kind)),
    ["user", "~hm", "Hello", "[image]"],
  );
});

test("tool calls are kept up to date and a plan is replaced", () => {
  let items: Item[] = [];
  items = applyUpdate(items, { sessionUpdate: "tool_call", toolCallId: "t", title: "Edit a", kind: "edit" });
  items = applyUpdate(items, {
    sessionUpdate: "tool_call_update",
    toolCallId: "t",
    status: "completed",
    content: [{ type: "diff", path: "/w/a", oldText: "x", newText: "y" }],
  });
  items = applyUpdate(items, { sessionUpdate: "plan", entries: [{ content: "one", status: "pending", priority: "high" }] });
  items = applyUpdate(items, { sessionUpdate: "plan", entries: [] });
  items = applyUpdate(items, { sessionUpdate: "tool_call", toolCallId: "u", title: "Run" });
  assert.equal(items.length, 3);
  const tool = items[0];
  assert.ok(tool?.kind === "tool" && tool.title === "Edit a" && tool.status === "completed" && tool.content[0]?.newText === "y");
  assert.deepEqual(items[1], { kind: "plan", entries: [] });
  assert.equal(settle(items)[2]?.kind === "tool" && (settle(items)[2] as { status: string }).status, "failed");
});
