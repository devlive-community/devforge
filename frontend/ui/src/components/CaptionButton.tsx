import type { ReactNode } from "react";

import { cn } from "../cn.ts";

export interface CaptionButtonProps {
  label: string;
  onClick: () => void;
  /** The close button: turns red on hover. */
  danger?: boolean | undefined;
  children: ReactNode;
}

/**
 * A window caption button (minimize, maximize, close) for windows without native decorations:
 * full title bar height, square edges, no tooltip (the system ones have none either).
 */
export function CaptionButton({ label, onClick, danger, children }: CaptionButtonProps) {
  return (
    <button
      type="button"
      aria-label={label}
      onClick={onClick}
      className={cn(
        "flex h-full w-11 cursor-default items-center justify-center text-fg-muted outline-none hover:text-fg focus-visible:bg-hover",
        danger ? "hover:bg-danger hover:text-fg-on-primary" : "hover:bg-hover",
      )}
    >
      {children}
    </button>
  );
}
