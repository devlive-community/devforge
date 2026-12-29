import { cn } from "@devforge/ui";
import { useRef, type PointerEvent } from "react";

export interface ShareHandleProps {
  /** Whether the two parts are side by side. */
  row: boolean;
  /** The first part, of 1. */
  ratio: number;
  label: string;
  onRatio(ratio: number): void;
}

/** The edge between two parts of its parent: drag it, or focus it and use the arrow keys. */
export function ShareHandle({ row, ratio, label, onRatio }: ShareHandleProps) {
  const handle = useRef<HTMLDivElement>(null);
  const move = (event: PointerEvent<HTMLDivElement>) => {
    const box = handle.current?.parentElement?.getBoundingClientRect();
    if (!box || !event.currentTarget.hasPointerCapture(event.pointerId)) return;
    onRatio(row ? (event.clientX - box.left) / box.width : (event.clientY - box.top) / box.height);
  };
  return (
    <div
      ref={handle}
      role="separator"
      tabIndex={0}
      aria-label={label}
      aria-orientation={row ? "vertical" : "horizontal"}
      aria-valuenow={Math.round(ratio * 100)}
      onPointerDown={(event) => event.currentTarget.setPointerCapture(event.pointerId)}
      onPointerMove={move}
      onKeyDown={(event) => {
        const step = event.key === (row ? "ArrowLeft" : "ArrowUp") ? -0.05 : event.key === (row ? "ArrowRight" : "ArrowDown") ? 0.05 : 0;
        if (step === 0) return;
        event.preventDefault();
        onRatio(ratio + step);
      }}
      className={cn(
        "relative z-10 shrink-0 bg-border outline-none transition-colors duration-150 hover:bg-primary focus-visible:bg-primary",
        "before:absolute before:content-['']",
        row ? "w-px cursor-col-resize before:inset-y-0 before:-right-1 before:-left-1" : "h-px cursor-row-resize before:inset-x-0 before:-top-1 before:-bottom-1",
      )}
    />
  );
}
