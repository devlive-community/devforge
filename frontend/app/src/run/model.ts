// The console's model, kept pure so it can be tested without a page.

import { PLAIN, parse, type Piece, type Style } from "./ansi.ts";

/** An execution as the core describes it (crates/app/devforge-desktop/src/executions.rs). */
export interface Execution {
  id: number;
  name: string;
  type: string;
  started: number;
  state: "starting" | "running" | "exited" | "failed";
  exitCode: number | null;
  signal: number | null;
  error: { code: string; params?: Record<string, unknown> } | null;
  stopped: boolean;
  /** Whether it is debugged. */
  debug?: boolean;
  /** Whether it runs tests, which it reports as a tree. */
  tests?: boolean;
}

/** `console` is what a debugger says. */
export type Stream = "stdout" | "stderr" | "command" | "console";

export interface Block {
  stream: Stream;
  pieces: Piece[];
}

/** What the console shows of one execution. */
export interface Output {
  blocks: Block[];
  /** Characters held, to keep within {@link OUTPUT_LIMIT}. */
  size: number;
  trimmed: boolean;
  /** The style each stream ends in, for its next text. */
  styles: Partial<Record<Stream, Style>>;
}

/** Characters of output the page keeps per execution. */
export const OUTPUT_LIMIT = 1_000_000;

export const EMPTY_OUTPUT: Output = { blocks: [], size: 0, trimmed: false, styles: {} };

/** `output` with `text` of `stream` added, the oldest dropped beyond the limit. */
export function append(output: Output, stream: Stream, text: string): Output {
  const { pieces, style } = parse(text, output.styles[stream] ?? PLAIN);
  const blocks = [...output.blocks];
  const last = blocks[blocks.length - 1];
  if (last && last.stream === stream) blocks[blocks.length - 1] = { stream, pieces: [...last.pieces, ...pieces] };
  else blocks.push({ stream, pieces });
  let size = output.size + text.length;
  let trimmed = output.trimmed;
  while (size > OUTPUT_LIMIT && blocks.length > 1) {
    const dropped = blocks.shift();
    size -= dropped ? dropped.pieces.reduce((sum, piece) => sum + piece.text.length, 0) : 0;
    trimmed = true;
  }
  return { blocks, size, trimmed, styles: { ...output.styles, [stream]: style } };
}

/** `executions` with `execution` in it, replacing the one with its id. */
export function upsert(executions: Execution[], execution: Execution): Execution[] {
  const at = executions.findIndex((e) => e.id === execution.id);
  if (at < 0) return [...executions, execution];
  const next = [...executions];
  next[at] = execution;
  return next;
}

export function isActive(execution: Execution): boolean {
  return execution.state === "starting" || execution.state === "running";
}
