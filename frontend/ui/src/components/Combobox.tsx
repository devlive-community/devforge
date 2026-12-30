import {
  FloatingPortal,
  autoUpdate,
  flip,
  offset,
  shift,
  size as fitSize,
  useDismiss,
  useFloating,
  useInteractions,
  useListNavigation,
  useRole,
} from "@floating-ui/react";
import { Check, ChevronDown } from "lucide-react";
import { useMemo, useRef, useState } from "react";

import { cn } from "../cn.ts";
import { popupItem, popupMuted, popupPanel } from "../popup.ts";
import { type ComboboxOption, filterOptions } from "../combobox.ts";
import { Spinner } from "./Spinner.tsx";
import { fieldClass } from "./Input.tsx";


export interface ComboboxProps {
  value: string;
  onValueChange: (value: string) => void;
  options: readonly ComboboxOption[];
  /** Called as the list opens and closes, e.g. to load the options when it opens. */
  onOpenChange?: ((open: boolean) => void) | undefined;
  loading?: boolean | undefined;
  /** Shown in the list when no option fits what is typed. */
  emptyText?: string | undefined;
  placeholder?: string | undefined;
  invalid?: boolean | undefined;
  disabled?: boolean | undefined;
  className?: string | undefined;
  "aria-label"?: string | undefined;
}

/**
 * A text field with a list to pick its value from: typing filters the list, and any text may
 * still be entered. The arrow keys move through the list, Enter takes the active option.
 */
export function Combobox({
  value,
  onValueChange,
  options,
  onOpenChange,
  loading,
  emptyText,
  placeholder,
  invalid,
  disabled,
  className,
  "aria-label": ariaLabel,
}: ComboboxProps) {
  const [open, setOpenState] = useState(false);
  const [activeIndex, setActiveIndex] = useState<number | null>(null);
  // What filters the list: the typed text, or nothing right after opening to see everything.
  const [filter, setFilter] = useState("");
  const listRef = useRef<(HTMLElement | null)[]>([]);
  const shown = useMemo(() => filterOptions(options, filter), [options, filter]);

  const setOpen = (next: boolean) => {
    if (next === open) return;
    setOpenState(next);
    if (!next) setActiveIndex(null);
    onOpenChange?.(next);
  };

  const { refs, floatingStyles, context } = useFloating({
    open,
    onOpenChange: setOpen,
    placement: "bottom-start",
    whileElementsMounted: autoUpdate,
    middleware: [
      offset(2),
      flip(),
      shift({ padding: 8 }),
      fitSize({
        padding: 8,
        apply({ rects, elements, availableHeight }) {
          elements.floating.style.width = `${rects.reference.width}px`;
          elements.floating.style.maxHeight = `${Math.min(availableHeight, 288)}px`;
        },
      }),
    ],
  });
  const { getReferenceProps, getFloatingProps, getItemProps } = useInteractions([
    useDismiss(context),
    useRole(context, { role: "listbox" }),
    useListNavigation(context, { listRef, activeIndex, onNavigate: setActiveIndex, virtual: true, loop: true }),
  ]);

  const choose = (option: ComboboxOption | undefined) => {
    if (!option) return;
    onValueChange(option.value);
    setOpen(false);
  };

  return (
    <div ref={refs.setPositionReference} className={cn("relative w-full", className)}>
      <input
        ref={refs.setReference}
        value={value}
        disabled={disabled}
        placeholder={placeholder}
        aria-label={ariaLabel}
        aria-invalid={invalid || undefined}
        aria-autocomplete="list"
        spellCheck={false}
        autoComplete="off"
        {...getReferenceProps({
          onChange: (event) => {
            const text = (event.target as HTMLInputElement).value;
            onValueChange(text);
            setFilter(text);
            setActiveIndex(null);
            setOpen(true);
          },
          onKeyDown: (event) => {
            if (event.key === "Enter" && open && activeIndex !== null) {
              event.preventDefault();
              choose(shown[activeIndex]);
            } else if (event.key === "ArrowDown" && !open) {
              setFilter("");
              setOpen(true);
            }
          },
        })}
        className={cn(fieldClass, "h-control-md pr-8 pl-2.5 text-[13px]")}
      />
      <button
        type="button"
        tabIndex={-1}
        disabled={disabled}
        aria-label={ariaLabel}
        onMouseDown={(event) => event.preventDefault()}
        onClick={() => {
          setFilter("");
          setOpen(!open);
          (refs.domReference.current as HTMLInputElement | null)?.focus();
        }}
        className="absolute inset-y-0 right-0 flex w-8 cursor-default items-center justify-center text-fg-muted outline-none hover:text-fg disabled:opacity-50"
      >
        {loading ? <Spinner className="size-3.5" /> : <ChevronDown size={14} />}
      </button>
      {open && (
        <FloatingPortal>
          <div ref={refs.setFloating} style={floatingStyles} {...getFloatingProps()} className={popupPanel}>
            {shown.length === 0 && <div className={cn(popupMuted, "px-2 py-1.5")}>{loading ? <Spinner className="size-3.5" /> : emptyText}</div>}
            {shown.map((option, index) => (
              <div
                key={option.value}
                ref={(node) => {
                  listRef.current[index] = node;
                }}
                role="option"
                aria-selected={option.value === value}
                {...getItemProps({
                  onMouseDown: (event) => event.preventDefault(),
                  onClick: () => choose(option),
                })}
                data-active={index === activeIndex ? "" : undefined}
                className={cn(popupItem, "gap-1.5 pl-1.5")}
              >
                <span className="flex w-4 shrink-0 justify-center">{option.value === value && <Check size={13} strokeWidth={2.5} />}</span>
                <span className="min-w-0 truncate">{option.label ?? option.value}</span>
                {option.detail && <span className={cn(popupMuted, "ml-auto min-w-0 shrink truncate pl-3 text-xs")}>{option.detail}</span>}
              </div>
            ))}
          </div>
        </FloatingPortal>
      )}
    </div>
  );
}
