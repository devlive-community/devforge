import {
  FloatingFocusManager,
  FloatingPortal,
  autoUpdate,
  flip,
  offset,
  shift,
  size as fitSize,
  useClick,
  useDismiss,
  useFloating,
  useInteractions,
  useListNavigation,
  useRole,
  useTypeahead,
} from "@floating-ui/react";
import { Check, ChevronDown } from "lucide-react";
import { useRef, useState, type ReactNode } from "react";

import { cn } from "../cn.ts";

export interface SelectOption<T> {
  value: T;
  label: string;
  icon?: ReactNode;
  disabled?: boolean | undefined;
}

const sizes = {
  sm: "h-control-sm px-2 text-xs",
  md: "h-control-md px-2.5 text-[13px]",
  lg: "h-control-lg px-3 text-[13px]",
} as const;

export interface SelectProps<T> {
  value: T | null;
  onValueChange: (value: T) => void;
  options: readonly SelectOption<T>[];
  placeholder?: string | undefined;
  disabled?: boolean | undefined;
  invalid?: boolean | undefined;
  size?: keyof typeof sizes;
  className?: string | undefined;
  "aria-label"?: string | undefined;
}

export function Select<T extends string | number>({
  value,
  onValueChange,
  options,
  placeholder,
  disabled,
  invalid,
  size = "md",
  className,
  "aria-label": ariaLabel,
}: SelectProps<T>) {
  const [open, setOpen] = useState(false);
  const [activeIndex, setActiveIndex] = useState<number | null>(null);
  const listRef = useRef<(HTMLElement | null)[]>([]);
  const labelsRef = useRef<(string | null)[]>(options.map((option) => option.label));
  labelsRef.current = options.map((option) => option.label);
  const selectedIndex = options.findIndex((option) => option.value === value);
  const selected = options[selectedIndex];

  const { refs, floatingStyles, context } = useFloating({
    open,
    onOpenChange: setOpen,
    placement: "bottom-start",
    whileElementsMounted: autoUpdate,
    middleware: [
      offset(4),
      flip(),
      shift({ padding: 8 }),
      fitSize({
        padding: 8,
        apply({ rects, elements, availableHeight }) {
          elements.floating.style.minWidth = `${rects.reference.width}px`;
          elements.floating.style.maxHeight = `${Math.min(availableHeight, 288)}px`;
        },
      }),
    ],
  });
  const { getReferenceProps, getFloatingProps, getItemProps } = useInteractions([
    useClick(context),
    useDismiss(context),
    useRole(context, { role: "listbox" }),
    useListNavigation(context, {
      listRef,
      activeIndex,
      selectedIndex: selectedIndex < 0 ? null : selectedIndex,
      onNavigate: setActiveIndex,
      loop: true,
    }),
    useTypeahead(context, {
      listRef: labelsRef,
      activeIndex,
      selectedIndex: selectedIndex < 0 ? null : selectedIndex,
      onMatch: open ? setActiveIndex : (index) => choose(index),
    }),
  ]);

  function choose(index: number) {
    const option = options[index];
    if (!option || option.disabled) return;
    onValueChange(option.value);
    setOpen(false);
  }

  return (
    <>
      <button
        ref={refs.setReference}
        type="button"
        disabled={disabled}
        aria-label={ariaLabel}
        aria-invalid={invalid || undefined}
        {...getReferenceProps()}
        className={cn(
          "inline-flex w-full cursor-default items-center justify-between gap-2 rounded-control border border-border bg-surface text-fg outline-none transition-colors duration-150 hover:border-border-strong focus-visible:border-primary focus-visible:ring-2 focus-visible:ring-ring disabled:pointer-events-none disabled:opacity-50 aria-invalid:border-danger",
          sizes[size],
          className,
        )}
      >
        <span className={cn("flex min-w-0 items-center gap-1.5 truncate", !selected && "text-fg-subtle")}>
          {selected?.icon}
          {selected?.label ?? placeholder}
        </span>
        <ChevronDown
          size={14}
          className={cn("shrink-0 text-fg-muted transition-transform duration-150", open && "rotate-180")}
        />
      </button>
      {open && (
        <FloatingPortal>
          <FloatingFocusManager context={context} modal={false}>
            <div
              ref={refs.setFloating}
              style={floatingStyles}
              {...getFloatingProps()}
              className="z-dropdown animate-pop-in overflow-auto rounded-popover bg-elevated p-1 shadow-popover outline-none"
            >
              {options.map((option, index) => (
                <div
                  key={String(option.value)}
                  ref={(node) => {
                    listRef.current[index] = node;
                  }}
                  role="option"
                  aria-selected={index === selectedIndex}
                  aria-disabled={option.disabled || undefined}
                  tabIndex={index === activeIndex ? 0 : -1}
                  {...getItemProps({
                    onClick: () => choose(index),
                    onKeyDown: (event) => {
                      if (event.key === "Enter" || event.key === " ") {
                        event.preventDefault();
                        choose(index);
                      }
                    },
                  })}
                  className={cn(
                    "flex cursor-default items-center justify-between gap-3 rounded-[calc(var(--df-radius-popover)-3px)] px-2 py-1 text-[13px] text-fg outline-none",
                    index === activeIndex && "bg-hover",
                    option.disabled && "pointer-events-none opacity-50",
                  )}
                >
                  <span className="flex min-w-0 items-center gap-1.5 truncate">
                    {option.icon}
                    {option.label}
                  </span>
                  {index === selectedIndex && <Check size={14} className="shrink-0 text-primary" />}
                </div>
              ))}
            </div>
          </FloatingFocusManager>
        </FloatingPortal>
      )}
    </>
  );
}
