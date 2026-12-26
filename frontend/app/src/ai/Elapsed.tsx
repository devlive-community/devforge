// How long something runs, counting on while it does.

import { useEffect, useState } from "react";

import { duration } from "../tasks/model.ts";

/** The time now, every second while `running`. */
export function useNow(running: boolean): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!running) return undefined;
    setNow(Date.now());
    const timer = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, [running]);
  return now;
}

/** The time from `from` to `to`, or to now. What ended within a second is not worth telling. */
export function Elapsed({ from, to }: { from: number | undefined; to?: number | undefined }) {
  const now = useNow(from !== undefined && to === undefined);
  if (from === undefined || (to !== undefined && to - from < 1000)) return null;
  return <span className="shrink-0 text-fg-subtle tabular-nums">{duration((to ?? now) - from)}</span>;
}
