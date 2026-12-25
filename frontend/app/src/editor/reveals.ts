/**
 * Places the editors are asked to show, such as where a definition is: each waits, by tab key,
 * until an editor on screen has shown it.
 *
 * An editor shows one only while it is on screen: a hidden one could not scroll to it, so it
 * shows it when it is shown itself (`flushReveal`). Once shown, a place is let go of at the next
 * turn of the event loop, not at once: React's development mode creates a new tab's editor
 * twice, and the second one, the one that stays, must show it too.
 */

/** A place in a file: zero-based line, UTF-16 columns `[from, to)`. */
export interface Position {
  line: number;
  from: number;
  to: number;
  /** The name declared there: where the place does not hold it, its declaration is shown. */
  name?: string;
  /** Text to look for: the first place holding it is shown instead. */
  text?: string | undefined;
}

/** Shows `position` if its editor is on screen; whether it did. */
export type Revealer = (position: Position) => boolean;

/** How each mounted editor shows a position, by tab key. */
const revealers = new Map<string, Revealer>();
/** Positions waiting to be shown, by tab key. */
const pending = new Map<string, Position>();

/** Shows what waits for tab `key` if its editor can now; lets go of it once shown. */
export function flushReveal(key: string): void {
  const position = pending.get(key);
  const reveal = revealers.get(key);
  if (!position || !reveal || !reveal(position)) return;
  setTimeout(() => {
    if (pending.get(key) === position) pending.delete(key);
  }, 0);
}

/** Asks the editor of tab `key` to show `position`, now or once it can. */
export function requestReveal(key: string, position: Position): void {
  pending.set(key, position);
  flushReveal(key);
}

/** Lets the editor of tab `key` show positions until the returned call. */
export function attachRevealer(key: string, reveal: Revealer): () => void {
  revealers.set(key, reveal);
  flushReveal(key);
  return () => {
    if (revealers.get(key) === reveal) revealers.delete(key);
  };
}
