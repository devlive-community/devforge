import type { HTMLAttributes, Ref } from "react";

import { cn } from "../cn.ts";

export interface ScrollAreaProps extends HTMLAttributes<HTMLDivElement> {
  /** Which way content scrolls. */
  axis?: "y" | "x" | "both";
  ref?: Ref<HTMLDivElement>;
}

/**
 * A scrolling region with the themed scrollbar; the gutter is kept so content never jumps. It is
 * positioned, so absolutely positioned content (screen-reader-only labels among it) scrolls and is
 * clipped with it instead of overflowing the nearest positioned ancestor outside.
 */
export function ScrollArea({ axis = "y", className, ...props }: ScrollAreaProps) {
  return (
    <div
      className={cn(
        "relative min-h-0 min-w-0 [scrollbar-gutter:stable]",
        axis === "y" && "overflow-x-hidden overflow-y-auto",
        axis === "x" && "overflow-x-auto overflow-y-hidden",
        axis === "both" && "overflow-auto",
        className,
      )}
      {...props}
    />
  );
}
