import {
  FloatingFocusManager,
  FloatingNode,
  FloatingOverlay,
  FloatingPortal,
  FloatingTree,
  useDismiss,
  useFloating,
  useFloatingNodeId,
  useFloatingParentNodeId,
  useInteractions,
  useRole,
} from "@floating-ui/react";
import { X } from "lucide-react";
import { useId, type ReactNode } from "react";

import { cn } from "../cn.ts";
import { IconButton } from "./IconButton.tsx";

/** Each width gives way to a small window: the overlay's padding (24px a side) stays free. */
const widths = {
  sm: "w-[min(380px,calc(100vw-48px))]",
  md: "w-[min(520px,calc(100vw-48px))]",
  lg: "w-[min(720px,calc(100vw-48px))]",
  /** Pages the user works in, such as settings and plugins. */
  xl: "w-[min(960px,calc(100vw-48px))]",
} as const;

export interface ModalProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: ReactNode;
  /** Accessible name of the close button. */
  closeLabel: string;
  description?: ReactNode;
  footer?: ReactNode;
  size?: keyof typeof widths;
  /** While true, Escape, the backdrop and the close button do nothing (e.g. while submitting). */
  busy?: boolean | undefined;
  /**
   * Whether Escape and a click on the backdrop close it (the default). Pages the user works in,
   * such as settings, pass false: only the close button closes them, so a stray click or key
   * never throws the work away.
   */
  dismissible?: boolean | undefined;
  children?: ReactNode;
  className?: string | undefined;
}

/**
 * A dialog that holds focus until it closes; focus returns to where it was. A dialog opened
 * from inside another one stacks on it: Escape and clicks outside close only the top one.
 */
export function Modal(props: ModalProps) {
  const parent = useFloatingParentNodeId();
  return parent === null ? (
    <FloatingTree>
      <ModalNode {...props} />
    </FloatingTree>
  ) : (
    <ModalNode {...props} />
  );
}

function ModalNode({
  open,
  onOpenChange,
  title,
  closeLabel,
  description,
  footer,
  size = "md",
  busy,
  dismissible = true,
  children,
  className,
}: ModalProps) {
  const titleId = useId();
  const descriptionId = useId();
  const nodeId = useFloatingNodeId();
  const { refs, context } = useFloating({
    nodeId,
    open,
    onOpenChange: (next) => {
      if (!busy) onOpenChange(next);
    },
  });
  const { getFloatingProps } = useInteractions([
    useDismiss(context, { enabled: dismissible, outsidePressEvent: "mousedown", bubbles: false }),
    useRole(context, { role: "dialog" }),
  ]);
  return <FloatingNode id={nodeId}>{open && (
    <FloatingPortal>
      {/* The page never scrolls, so the overlay leaves the body's overflow alone. The dialog fits
          the window and scrolls inside, so the overlay never scrolls either. Its height is told
          from the window's: the grid's row grows with the dialog, so max-h-full would not limit it. */}
      <FloatingOverlay className="z-modal grid animate-fade-in place-items-center bg-overlay p-6" style={{ overflow: "clip" }}>
        <FloatingFocusManager context={context} initialFocus={-1} returnFocus>
          <div
            ref={refs.setFloating}
            aria-labelledby={titleId}
            aria-describedby={description ? descriptionId : undefined}
            aria-modal="true"
            {...getFloatingProps()}
            className={cn(
              "flex max-h-[calc(100dvh-48px)] max-w-full animate-pop-in flex-col rounded-card bg-elevated shadow-modal outline-none",
              widths[size],
              className,
            )}
          >
            <header className="flex shrink-0 items-start gap-3 px-5 pt-4 pb-2">
              <div className="min-w-0 flex-1">
                <h2 id={titleId} className="text-sm font-semibold text-fg">
                  {title}
                </h2>
                {description && (
                  <p id={descriptionId} className="mt-1 text-[13px] text-fg-muted">
                    {description}
                  </p>
                )}
              </div>
              <IconButton
                label={closeLabel}
                noTooltip
                size="sm"
                disabled={busy}
                icon={<X size={14} />}
                onClick={() => onOpenChange(false)}
                className="-mr-2"
              />
            </header>
            {children !== undefined && <div className="min-h-0 overflow-auto px-5 py-2 text-[13px] text-fg">{children}</div>}
            {footer && <footer className="flex shrink-0 justify-end gap-2 px-5 pt-3 pb-4">{footer}</footer>}
          </div>
        </FloatingFocusManager>
      </FloatingOverlay>
    </FloatingPortal>
  )}</FloatingNode>;
}
