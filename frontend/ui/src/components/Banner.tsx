import { cva } from "class-variance-authority";
import { CircleAlert, Info, TriangleAlert, X } from "lucide-react";
import type { ReactNode } from "react";

import { cn } from "../cn.ts";
import { IconButton } from "./IconButton.tsx";

const bannerVariants = cva("flex min-h-8 items-center gap-2 border-b border-border px-3 py-1 text-[13px] text-fg", {
  variants: {
    tone: {
      info: "bg-info-soft",
      warning: "bg-warning-soft",
      danger: "bg-danger-soft",
    },
  },
  defaultVariants: { tone: "info" },
});

const icons = {
  info: <Info size={14} className="shrink-0 text-info" />,
  warning: <TriangleAlert size={14} className="shrink-0 text-warning" />,
  danger: <CircleAlert size={14} className="shrink-0 text-danger" />,
} as const;

export type BannerTone = keyof typeof icons;

export interface BannerProps {
  tone?: BannerTone | undefined;
  children: ReactNode;
  /** Buttons after the text, such as small `Button`s. */
  actions?: ReactNode;
  /** Accessible name of the close button; without `onClose` there is none. */
  closeLabel?: string | undefined;
  onClose?: (() => void) | undefined;
  className?: string | undefined;
}

/** A full-width strip above some content that tells of something to act on, with its buttons. */
export function Banner({ tone = "info", children, actions, closeLabel, onClose, className }: BannerProps) {
  return (
    <div role="status" className={cn(bannerVariants({ tone }), className)}>
      {icons[tone]}
      {/* In a narrow place the text wraps and the buttons go below it: nothing told is cut off. */}
      <div className="flex min-w-0 flex-1 flex-wrap items-center gap-x-2 gap-y-1">
        <div className="max-h-32 min-w-0 flex-1 basis-40 overflow-y-auto break-words whitespace-pre-line">{children}</div>
        {actions && <div className="flex flex-wrap items-center gap-1.5">{actions}</div>}
      </div>
      {onClose && (
        <IconButton label={closeLabel ?? ""} noTooltip size="sm" icon={<X size={14} />} onClick={onClose} className="-mr-1" />
      )}
    </div>
  );
}
