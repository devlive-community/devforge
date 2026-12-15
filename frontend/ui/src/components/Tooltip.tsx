import {
  FloatingPortal,
  autoUpdate,
  flip,
  offset,
  shift,
  useDismiss,
  useFloating,
  useFocus,
  useHover,
  useInteractions,
  useRole,
  type Placement,
} from "@floating-ui/react";
import { cloneElement, isValidElement, useState, type ReactElement, type ReactNode, type Ref } from "react";

import { cn } from "../cn.ts";

export interface TooltipProps {
  content: ReactNode;
  /** One element that accepts a ref and event handlers. */
  children: ReactElement<Record<string, unknown> & { ref?: Ref<HTMLElement> }>;
  placement?: Placement;
  /** Milliseconds before showing on hover. */
  delay?: number | undefined;
}

/**
 * A short hint on hover or keyboard focus, closed by a press on its element. Use it instead of
 * the `title` attribute.
 */
export function Tooltip({ content, children, placement = "bottom", delay = 400 }: TooltipProps) {
  const [open, setOpen] = useState(false);
  const { refs, floatingStyles, context } = useFloating({
    open,
    onOpenChange: setOpen,
    placement,
    whileElementsMounted: autoUpdate,
    middleware: [offset(6), flip(), shift({ padding: 6 })],
  });
  const { getReferenceProps, getFloatingProps } = useInteractions([
    useHover(context, { delay: { open: delay, close: 0 }, move: false }),
    useFocus(context, { visibleOnly: true }),
    // Pressing the element closes it: the hint is read, the action taken; it comes back
    // once the pointer leaves and returns.
    useDismiss(context, { referencePress: true }),
    useRole(context, { role: "tooltip" }),
  ]);
  if (!isValidElement(children)) return children;
  return (
    <>
      {cloneElement(children, getReferenceProps({ ref: refs.setReference, ...children.props }))}
      {open && content !== undefined && content !== "" && (
        <FloatingPortal>
          <div
            ref={refs.setFloating}
            style={floatingStyles}
            {...getFloatingProps()}
            className={cn(
              // Long words such as file paths break anywhere rather than run out of the box.
              "pointer-events-none z-tooltip max-w-[min(28rem,calc(100vw-12px))] animate-fade-in rounded-[4px] bg-elevated px-1.5 py-0.5 text-xs leading-5 wrap-anywhere text-fg shadow-popover",
            )}
          >
            {content}
          </div>
        </FloatingPortal>
      )}
    </>
  );
}
