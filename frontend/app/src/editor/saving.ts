// The saving under way. A tab closed right after saving waits for it, instead of asking about
// changes the user has just saved.

/** Settled when nothing is being saved. */
let saving: Promise<unknown> = Promise.resolve();

/** Counts `work`, however it ends, as saving until it does; gives it back. */
export function whileSaving<T>(work: Promise<T>): Promise<T> {
  saving = Promise.allSettled([saving, work]);
  return work;
}

/** Waits until nothing is being saved, what begins meanwhile included. */
export async function saved(): Promise<void> {
  let last: Promise<unknown>;
  do {
    last = saving;
    await last;
  } while (last !== saving);
}

/** Settles when what was typed has reached the core. */
let typed: () => Promise<unknown> = () => Promise.resolve();

/** Lets actions wait for `typing`, which settles when what was typed has reached the core. */
export function actAfter(typing: () => Promise<unknown>): void {
  typed = typing;
}

/**
 * Runs action `id` with `request` once what was typed before has reached the core, whose text
 * is what an action saves, runs or formats. One that saves counts as saving from here on.
 */
export function runAction<T>(id: string, request: () => Promise<T>): Promise<T> {
  const work = typed().then(request);
  return id === "platform.saveAll" ? whileSaving(work) : work;
}
