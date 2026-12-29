import { useEffect, useId, useRef, useState, type KeyboardEvent, type ReactNode } from "react";

import { cn } from "../cn.ts";

export interface TabItem<T> {
  value: T;
  label: ReactNode;
  icon?: ReactNode;
  disabled?: boolean | undefined;
}

export interface TabsProps<T> {
  value: T;
  onValueChange: (value: T) => void;
  items: readonly TabItem<T>[];
  /** Rendered in the panel of the selected tab. */
  children?: ReactNode;
  className?: string | undefined;
  "aria-label"?: string | undefined;
}

/** Tabs with an underline; ←/→, Home and End move between them. Those that do not fit scroll, with
 * the wheel too, and fade out at the edge they go on behind. */
export function Tabs<T extends string>({ value, onValueChange, items, children, className, ...rest }: TabsProps<T>) {
  const base = useId();
  const refs = useRef<(HTMLButtonElement | null)[]>([]);
  const list = useRef<HTMLDivElement>(null);
  const [more, setMore] = useState({ before: false, after: false });

  useEffect(() => {
    const node = list.current;
    if (!node) return;
    const measure = () => {
      const before = node.scrollLeft > 1;
      const after = node.scrollLeft + node.clientWidth < node.scrollWidth - 1;
      setMore((was) => (was.before === before && was.after === after ? was : { before, after }));
    };
    // A mouse's wheel only turns up and down. At either end it goes on to scroll the page.
    const wheel = (event: WheelEvent) => {
      if (event.ctrlKey || Math.abs(event.deltaX) >= Math.abs(event.deltaY)) return;
      const was = node.scrollLeft;
      node.scrollLeft += event.deltaY;
      if (node.scrollLeft !== was) event.preventDefault();
    };
    measure();
    const sizes = new ResizeObserver(measure);
    sizes.observe(node);
    node.addEventListener("scroll", measure, { passive: true });
    node.addEventListener("wheel", wheel, { passive: false });
    return () => {
      sizes.disconnect();
      node.removeEventListener("scroll", measure);
      node.removeEventListener("wheel", wheel);
    };
  }, [items.length]);

  const fade = `linear-gradient(to right, ${more.before ? "transparent, black 32px" : "black"}, ${more.after ? "black calc(100% - 32px), transparent" : "black"})`;
  const enabled = items.map((item, index) => (item.disabled ? -1 : index)).filter((index) => index >= 0);

  function move(event: KeyboardEvent, from: number) {
    const position = enabled.indexOf(from);
    let next: number | undefined;
    if (event.key === "ArrowRight") next = enabled[(position + 1) % enabled.length];
    else if (event.key === "ArrowLeft") next = enabled[(position - 1 + enabled.length) % enabled.length];
    else if (event.key === "Home") next = enabled[0];
    else if (event.key === "End") next = enabled.at(-1);
    if (next === undefined) return;
    event.preventDefault();
    const item = items[next];
    if (!item) return;
    onValueChange(item.value);
    refs.current[next]?.focus();
  }

  return (
    <div className={cn("flex min-h-0 flex-col", className)}>
      <div ref={list} role="tablist" aria-label={rest["aria-label"]} style={more.before || more.after ? { maskImage: fade } : undefined} className="flex shrink-0 gap-1 overflow-x-auto px-1 shadow-[inset_0_-1px_0_var(--df-border)] [scrollbar-width:none]">
        {items.map((item, index) => {
          const selected = item.value === value;
          return (
            <button
              key={item.value}
              ref={(node) => {
                refs.current[index] = node;
              }}
              id={`${base}-tab-${item.value}`}
              type="button"
              role="tab"
              aria-selected={selected}
              aria-controls={`${base}-panel`}
              tabIndex={selected ? 0 : -1}
              disabled={item.disabled}
              onClick={(event) => {
                event.currentTarget.scrollIntoView({ block: "nearest", inline: "nearest" });
                onValueChange(item.value);
              }}
              onKeyDown={(event) => move(event, index)}
              className={cn(
                "relative inline-flex h-control-lg shrink-0 cursor-default items-center gap-1.5 whitespace-nowrap border-b-2 px-2.5 text-[13px] outline-none transition-colors duration-150 focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring disabled:pointer-events-none disabled:opacity-50",
                selected ? "border-primary text-fg" : "border-transparent text-fg-muted hover:text-fg",
              )}
            >
              {item.icon}
              {item.label}
            </button>
          );
        })}
      </div>
      {children !== undefined && (
        <div
          id={`${base}-panel`}
          role="tabpanel"
          aria-labelledby={`${base}-tab-${value}`}
          className="min-h-0 flex-1 outline-none"
        >
          {children}
        </div>
      )}
    </div>
  );
}
