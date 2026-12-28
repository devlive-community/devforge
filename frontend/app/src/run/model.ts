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
  /** The configuration that runs before it, while it does. */
  waiting?: string | null;
  /** Whether it is debugged. */
  debug?: boolean;
  /** Whether the lines it goes through are measured. */
  coverage?: boolean;
  /** Whether it runs tests, which it reports as a tree. */
  tests?: boolean;
  /** Whether its type can tell what its threads do. */
  threads?: boolean;
  /** Whether it is only text shown beside the runs, which this page alone knows. */
  note?: boolean;
  /** What it does with the whole project, for one that runs no configuration. */
  build?: BuildAction | null;
  /** Where its program said it can be reached. */
  addresses?: string[];
}

/** How a configuration is started. */
export type RunMode = "run" | "debug" | "coverage";

/** How `execution` was started, to start it so again. */
export function modeOf(execution: Execution): RunMode {
  if (execution.debug) return "debug";
  return execution.coverage ? "coverage" : "run";
}

export type BuildAction = "build" | "rebuild" | "clean" | "check" | "module";

/** `console` is what a debugger says. */
export type Stream = "stdout" | "stderr" | "command" | "console";

export interface Block {
  /** Stable while the block is kept, for the page to render only blocks that changed. */
  id: number;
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
  /** The id of the next block. */
  next: number;
}

/** Characters of output the page keeps per execution. */
export const OUTPUT_LIMIT = 1_000_000;

/**
 * Pieces a block holds at most: output runs on in a new block of the same stream beyond it, so
 * adding to it and drawing it again cost the same however long the output grows.
 */
export const BLOCK_PIECES = 200;

export const EMPTY_OUTPUT: Output = { blocks: [], size: 0, trimmed: false, styles: {}, next: 0 };

const length = (pieces: readonly Piece[]) => pieces.reduce((sum, piece) => sum + piece.text.length, 0);

/** `output` with `text` of `stream` added, the oldest dropped beyond the limit. */
export function append(output: Output, stream: Stream, text: string): Output {
  const { pieces, style } = parse(text, output.styles[stream] ?? PLAIN);
  const blocks = [...output.blocks];
  let next = output.next;
  let rest = pieces;
  const last = blocks[blocks.length - 1];
  if (last && last.stream === stream && last.pieces.length < BLOCK_PIECES) {
    const room = BLOCK_PIECES - last.pieces.length;
    blocks[blocks.length - 1] = { ...last, pieces: [...last.pieces, ...rest.slice(0, room)] };
    rest = rest.slice(room);
  }
  for (let at = 0; at < rest.length; at += BLOCK_PIECES) {
    blocks.push({ id: next++, stream, pieces: rest.slice(at, at + BLOCK_PIECES) });
  }
  let size = output.size + length(pieces);
  let trimmed = output.trimmed;
  while (size > OUTPUT_LIMIT && blocks.length > 1) {
    const dropped = blocks.shift();
    size -= dropped ? length(dropped.pieces) : 0;
    trimmed = true;
  }
  // One block still too long (a few huge lines): its oldest text goes.
  const first = blocks[0];
  if (size > OUTPUT_LIMIT && first) {
    let over = size - OUTPUT_LIMIT;
    const kept: Piece[] = [];
    for (const piece of first.pieces) {
      if (over >= piece.text.length) {
        over -= piece.text.length;
        continue;
      }
      kept.push(over > 0 ? { ...piece, text: piece.text.slice(over) } : piece);
      over = 0;
    }
    blocks[0] = { ...first, pieces: kept };
    size = OUTPUT_LIMIT;
    trimmed = true;
  }
  return { blocks, size, trimmed, styles: { ...output.styles, [stream]: style }, next };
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
