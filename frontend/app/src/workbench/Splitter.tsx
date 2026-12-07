import { cn } from "@devforge/ui";
import { useRef, type KeyboardEvent, type PointerEvent } from "react";

import type { Anchor } from "./types.ts";

export interface SplitterProps {
  /** The panel this splitter resizes. */
  anchor: Anchor;
  size: number;
  label: string;
  /** `commit` is false while dragging and true when the drag or key press ends. */
  onResize(size: number, commit: boolean): void;
}

const STEP = 16;

/** The edge between a panel and the editor area: drag it, or focus it and use the arrow keys. */
export function Splitter({ anchor, size, label, onResize }: SplitterProps) {
  const drag = useRef<{ start: number; size: number } | null>(null);
  const vertical = anchor !== "bottom";
  // Moving the pointer right grows a left panel and shrinks a right one; up grows the bottom.
  const sign = anchor === "left" ? 1 : -1;
  const position = (event: PointerEvent) => (vertical ? event.clientX : event.clientY);

  const onPointerDown = (event: PointerEvent<HTMLDivElement>) => {
    if (event.button !== 0) return;
    event.currentTarget.setPointerCapture(event.pointerId);
    drag.current = { start: position(event), size };
  };
  const onPointerMove = (event: PointerEvent<HTMLDivElement>) => {
    const current = drag.current;
    if (current) onResize(current.size + sign * (position(event) - current.start), false);
  };
  const onPointerUp = (event: PointerEvent<HTMLDivElement>) => {
    const current = drag.current;
    if (!current) return;
    drag.current = null;
    onResize(current.size + sign * (position(event) - current.start), true);
  };
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const grow = vertical ? (anchor === "left" ? "ArrowRight" : "ArrowLeft") : "ArrowUp";
    const shrink = vertical ? (anchor === "left" ? "ArrowLeft" : "ArrowRight") : "ArrowDown";
    if (event.key === grow) onResize(size + STEP, true);
    else if (event.key === shrink) onResize(size - STEP, true);
    else return;
    event.preventDefault();
  };

  return (
    <div
      role="separator"
      tabIndex={0}
      aria-label={label}
      aria-orientation={vertical ? "vertical" : "horizontal"}
      aria-valuenow={size}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={onPointerUp}
      onPointerCancel={onPointerUp}
      onKeyDown={onKeyDown}
      className={cn(
        "relative z-10 shrink-0 bg-border outline-none transition-colors duration-150 hover:bg-primary focus-visible:bg-primary",
        // A 1px line with a wider invisible grip.
        "before:absolute before:content-['']",
        vertical
          ? "w-px cursor-col-resize before:inset-y-0 before:-left-1 before:-right-1"
          : "h-px cursor-row-resize before:inset-x-0 before:-top-1 before:-bottom-1",
      )}
    />
  );
}
