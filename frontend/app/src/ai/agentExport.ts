// A session as Markdown, for the user to keep or to give to someone.

import { isContext, isSummary, keepsTasks, meantBy, summary } from "./agentModel.ts";
import type { AgentMessage } from "./agentStore.ts";

export interface ExportWords {
  user: string;
  agent: string;
  /** What was read or changed, e.g. "Tool". */
  tool: string;
}

/** What the user and the agent said, and the tools it used, without their results. */
export function markdownOf(title: string, messages: readonly AgentMessage[], words: ExportWords): string {
  const parts = [`# ${title}`];
  let speaker = "";
  for (const message of messages) {
    const said = message.content.flatMap((block) => {
      if (block.type === "text") return isContext(block.text) || !block.text.trim() ? [] : [isSummary(block.text) ? quoted(block.text) : block.text.trim()];
      if (block.type !== "toolUse" || keepsTasks(block.name)) return [];
      const { name, input } = meantBy(block);
      const about = summary(name, input);
      return [`- ${words.tool}: ${coded(name)}${about ? ` ${coded(about)}` : ""}`];
    });
    if (!said.length) continue;
    const by = message.role === "user" ? words.user : words.agent;
    if (by !== speaker) parts.push(`## ${by}`);
    speaker = by;
    parts.push(...said);
  }
  return `${parts.join("\n\n")}\n`;
}

const quoted = (text: string) => text.trim().replace(/^/gm, "> ");

/** `text` as code on one line, whatever backticks it has. */
function coded(text: string): string {
  const line = text.replace(/\s+/g, " ").trim();
  const longest = Math.max(0, ...(line.match(/`+/g) ?? []).map((run) => run.length));
  const fence = "`".repeat(longest + 1);
  return longest ? `${fence} ${line} ${fence}` : `${fence}${line}${fence}`;
}

/** A name for the file: the title without what file systems refuse. */
export function fileNameOf(title: string): string {
  // eslint-disable-next-line no-control-regex
  const safe = title.replace(/[\\/:*?"<>|\u0000-\u001f]+/g, " ").replace(/\s+/g, " ").trim().slice(0, 60).replace(/[. ]+$/, "");
  return `${safe || "session"}.md`;
}
