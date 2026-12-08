import {
  FloatingFocusManager,
  FloatingPortal,
  autoUpdate,
  flip,
  offset,
  shift,
  useClick,
  useDismiss,
  useFloating,
  useInteractions,
  useRole,
  type Placement,
} from "@floating-ui/react";
import { cloneElement, isValidElement, useState, type ReactElement, type ReactNode, type Ref } from "react";

import { cn } from "../cn.ts";

export interface PopoverProps {
  /** One element that accepts a ref and event handlers; a click on it opens and closes. */
  children: ReactElement<Record<string, unknown> & { ref?: Ref<HTMLElement> }>;
  content: ReactNode;
  /** Names the popover for assistive technology. */
  label: string;
  placement?: Placement;
  /** Controlled: whether it is open. */
  open?: boolean | undefined;
  onOpenChange?: ((open: boolean) => void) | undefined;
  className?: string | undefined;
}

/** A panel that opens from an element, closed by Escape or a click elsewhere. */
export function Popover({ children, content, label, placement = "bottom-start", open: controlled, onOpenChange, className }: PopoverProps) {
  const [own, setOwn] = useState(false);
  const open = controlled ?? own;
  const setOpen = (next: boolean) => {
    setOwn(next);
    onOpenChange?.(next);
  };
  const { refs, floatingStyles, context } = useFloating({
    open,
    onOpenChange: setOpen,
    placement,
    whileElementsMounted: autoUpdate,
    middleware: [offset(4), flip(), shift({ padding: 8 })],
  });
  const { getReferenceProps, getFloatingProps } = useInteractions([useClick(context), useDismiss(context), useRole(context, { role: "dialog" })]);
  if (!isValidElement(children)) return children;
  return (
    <>
      {cloneElement(children, getReferenceProps({ ref: refs.setReference, ...children.props }))}
      {open && (
        <FloatingPortal>
          <FloatingFocusManager context={context} modal={false} initialFocus={-1}>
            <div
              ref={refs.setFloating}
              style={floatingStyles}
              aria-label={label}
              {...getFloatingProps()}
              className={cn("z-dropdown animate-fade-in rounded-popover bg-elevated shadow-popover outline-none", className)}
            >
              {content}
            </div>
          </FloatingFocusManager>
        </FloatingPortal>
      )}
    </>
  );
}
