// Pressing Shift twice in quick succession, with nothing else in between, opens search.

/** The longest pause between the two presses, in milliseconds. */
export const DOUBLE_SHIFT_MS = 350;

/** Feeds key presses, and whatever else is done under another name; returns true on the second Shift of a double press. */
export function doubleShiftDetector(window = DOUBLE_SHIFT_MS): (key: string, at: number, repeat: boolean) => boolean {
  let last: number | null = null;
  return (key, at, repeat) => {
    if (key !== "Shift") {
      last = null;
      return false;
    }
    if (repeat) return false;
    if (last !== null && at - last <= window) {
      last = null;
      return true;
    }
    last = at;
    return false;
  };
}
