import assert from "node:assert/strict";
import { test } from "node:test";

import { fileNameOf, markdownOf } from "./agentExport.ts";
import type { AgentMessage } from "./agentStore.ts";

test("a session is told as Markdown, without what only the model heard", () => {
  const messages = [
    { role: "user", content: [{ type: "text", text: '<context kind="file">secret</context>' }, { type: "text", text: "Fix it" }] },
    { role: "assistant", content: [{ type: "text", text: "I look." }, { type: "toolUse", id: "1", name: "read_file", input: { path: "a`b.rs" } }] },
    { role: "user", content: [{ type: "toolResult", toolUseId: "1", content: "long" }] },
    { role: "assistant", content: [{ type: "text", text: "Done." }] },
  ] as unknown as AgentMessage[];
  assert.equal(
    markdownOf("Fix it", messages, { user: "You", agent: "Agent", tool: "Tool" }),
    "# Fix it\n\n## You\n\nFix it\n\n## Agent\n\nI look.\n\n- Tool: `read_file` `` a`b.rs ``\n\nDone.\n",
  );
});

test("file names hold nothing a file system refuses", () => {
  assert.equal(fileNameOf('a/b: "c"?'), "a b c.md");
  assert.equal(fileNameOf("..."), "session.md");
});
