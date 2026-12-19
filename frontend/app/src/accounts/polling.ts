// What a device sign-in does after each answer of the service: wait and ask again, or stop.

/** A service's answer to "has the user approved the code yet?". */
export type PollStatus = "pending" | "slowDown" | "done" | "denied" | "expired";

/** What follows an answer: ask again after `wait` seconds, or stop (`outcome`). */
export type PollStep = { wait: number } | { outcome: "done" | "denied" | "expired" };

/** The step after `status`, the service having asked to be asked every `interval` seconds;
 * asked too often, it wants five seconds more each time. */
export function pollStep(status: PollStatus, interval: number): PollStep {
  const every = Math.max(1, interval);
  if (status === "pending") return { wait: every };
  if (status === "slowDown") return { wait: every + 5 };
  return { outcome: status };
}

/** Whether a sign-in begun at `started` (ms) that lasts `expiresIn` seconds is over at `now`. */
export function expired(started: number, expiresIn: number, now: number): boolean {
  return expiresIn > 0 && now - started >= expiresIn * 1000;
}
