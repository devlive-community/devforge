// Files that are not text have no document, so nothing says when they change on disk: a tab on
// screen looks now and then, also at files outside the project.

import { useEffect, useRef, useState } from "react";

import { core } from "../dfp.ts";

const EVERY = 2000;
/** A file that is still being written changes again within this time. */
const SETTLED = 500;

interface Stamp {
  size: number;
  modified: number;
}

const same = (a: Stamp | null, b: Stamp | null): boolean => a?.size === b?.size && a?.modified === b?.modified;

/** The size of the file at `path`, `size` when it was opened, and a number that grows with each change. */
export function useFreshSize(path: string, size: number, visible: boolean): { size: number; turn: number } {
  const [state, setState] = useState({ size, turn: 0 });
  const shown = useRef<Stamp | null>(null);
  useEffect(() => {
    if (!visible) return;
    let live = true;
    let timer = 0;
    let before: Stamp | null = null;
    const look = async () => {
      let wait = EVERY;
      try {
        const client = document.hidden ? null : await core();
        const now = await client?.request<Stamp>("files/bytes", { path, from: 0, length: 0 });
        if (!live) return;
        if (now) {
          shown.current ??= { size, modified: now.modified };
          if (same(now, shown.current)) before = null;
          else if (same(now, before)) {
            shown.current = now;
            before = null;
            setState(({ turn }) => ({ size: now.size, turn: turn + 1 }));
          } else {
            before = now;
            wait = SETTLED;
          }
        }
      } catch {
        // Gone, maybe only until it is written anew: what was read stays.
      }
      if (live) timer = window.setTimeout(() => void look(), wait);
    };
    void look();
    return () => {
      live = false;
      window.clearTimeout(timer);
    };
  }, [path, size, visible]);
  return state;
}
