import { useRef, useState, type KeyboardEvent, type PointerEvent } from "react";

import { cn } from "../cn.ts";
import { toHsv, toRgb, type Hsv, type Rgb } from "../hsv.ts";

export interface PickedColor extends Rgb {
  /** From 0 to 1. */
  a: number;
}

export interface ColorPickerProps {
  value: PickedColor;
  /** While a handle is moved. */
  onChange: (color: PickedColor) => void;
  /** Once it is let go, or moved with a key. */
  onCommit: (color: PickedColor) => void;
  labels: { shade: string; hue: string; opacity: string };
}

const clamp = (value: number) => Math.min(Math.max(value, 0), 1);
const HUES = [0, 60, 120, 180, 240, 300, 360].map((h) => `hsl(${h} 100% 50%)`).join(", ");
const HANDLE = "pointer-events-none absolute size-3 -translate-x-1/2 -translate-y-1/2 rounded-full border-2 border-white shadow-popover";

/** A shade to choose in a square, with sliders for its hue and how much it lets through. */
export function ColorPicker({ value, onChange, onCommit, labels }: ColorPickerProps) {
  // Gray has no hue and black no saturation: what the handles say is kept while it is the same color.
  const [kept, setKept] = useState<Hsv>(() => toHsv(value));
  const same = toRgb(kept);
  const shown = same.r === value.r && same.g === value.g && same.b === value.b ? kept : toHsv(value);
  const latest = useRef(value);
  latest.current = value;

  const put = (hsv: Hsv, a = latest.current.a) => {
    setKept(hsv);
    const color = { ...toRgb(hsv), a };
    latest.current = color;
    onChange(color);
  };
  /** Follows a pointer over an element: `x` and `y` from 0 to 1. */
  const drag = (move: (x: number, y: number) => void) => {
    const follow = (event: PointerEvent<HTMLElement>) => {
      const box = event.currentTarget.getBoundingClientRect();
      move(clamp((event.clientX - box.left) / box.width), clamp((event.clientY - box.top) / box.height));
    };
    return {
      onPointerDown: (event: PointerEvent<HTMLElement>) => {
        if (event.button !== 0) return;
        event.currentTarget.setPointerCapture(event.pointerId);
        follow(event);
      },
      onPointerMove: (event: PointerEvent<HTMLElement>) => event.currentTarget.hasPointerCapture(event.pointerId) && follow(event),
      onPointerUp: () => onCommit(latest.current),
    };
  };
  const keys = (move: (dx: number, dy: number) => void) => (event: KeyboardEvent) => {
    const step = event.shiftKey ? 0.1 : 0.01;
    const by = { ArrowLeft: [-step, 0], ArrowRight: [step, 0], ArrowUp: [0, -step], ArrowDown: [0, step] }[event.key];
    if (!by) return;
    event.preventDefault();
    move(by[0] as number, by[1] as number);
    onCommit(latest.current);
  };
  const { h, s, v } = shown;
  const solid = `rgb(${value.r} ${value.g} ${value.b})`;
  const percent = (part: number) => Math.round(part * 100);
  const ring = "relative cursor-pointer touch-none outline-none focus-visible:ring-2 focus-visible:ring-ring";
  return (
    <div className="flex flex-col gap-2.5 select-none">
      <div
        role="slider"
        tabIndex={0}
        aria-label={labels.shade}
        aria-valuenow={percent(s)}
        aria-valuetext={`${percent(s)}%, ${percent(v)}%`}
        {...drag((x, y) => put({ h, s: x, v: 1 - y }))}
        onKeyDown={keys((dx, dy) => put({ h, s: clamp(s + dx), v: clamp(v - dy) }))}
        style={{ background: `linear-gradient(to top, black, transparent), linear-gradient(to right, white, hsl(${h} 100% 50%))` }}
        className={cn(ring, "h-32 rounded-control")}
      >
        <span className={HANDLE} style={{ left: `${s * 100}%`, top: `${(1 - v) * 100}%`, background: solid }} />
      </div>
      <div
        role="slider"
        tabIndex={0}
        aria-label={labels.hue}
        aria-valuemin={0}
        aria-valuemax={360}
        aria-valuenow={Math.round(h)}
        {...drag((x) => put({ h: x * 360, s, v }))}
        onKeyDown={keys((dx, dy) => put({ h: clamp(h / 360 + dx - dy) * 360, s, v }))}
        style={{ background: `linear-gradient(to right, ${HUES})` }}
        className={cn(ring, "h-3 rounded-full")}
      >
        <span className={HANDLE} style={{ left: `${(h / 360) * 100}%`, top: "50%", background: `hsl(${h} 100% 50%)` }} />
      </div>
      <div
        role="slider"
        tabIndex={0}
        aria-label={labels.opacity}
        aria-valuenow={percent(value.a)}
        {...drag((x) => put(shown, x))}
        onKeyDown={keys((dx, dy) => put(shown, clamp(value.a + dx - dy)))}
        style={{ background: `linear-gradient(to right, transparent, ${solid}), conic-gradient(var(--df-border) 25%, transparent 0 50%, var(--df-border) 0 75%, transparent 0) 0 0 / 8px 8px` }}
        className={cn(ring, "h-3 rounded-full")}
      >
        <span className={HANDLE} style={{ left: `${value.a * 100}%`, top: "50%", background: solid }} />
      </div>
    </div>
  );
}
