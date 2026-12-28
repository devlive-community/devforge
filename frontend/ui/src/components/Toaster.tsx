import { CircleAlert, CircleCheck, Info, TriangleAlert, X } from "lucide-react";
import { useSyncExternalStore } from "react";
import { createPortal } from "react-dom";

import { cn } from "../cn.ts";
import { toasts, type ToastTone } from "../toasts.ts";
import { Button } from "./Button.tsx";
import { IconButton } from "./IconButton.tsx";

export const toastIcons: Record<ToastTone, typeof Info> = {
  info: Info,
  success: CircleCheck,
  warning: TriangleAlert,
  danger: CircleAlert,
};

export const toastColors: Record<ToastTone, string> = {
  info: "text-info",
  success: "text-success",
  warning: "text-warning",
  danger: "text-danger",
};

/** Where toasts appear. Mount once near the root. */
export function Toaster({ closeLabel }: { closeLabel: string }) {
  const items = useSyncExternalStore(toasts.subscribe, toasts.items, toasts.items);
  if (items.length === 0) return null;
  return createPortal(
    <div className="pointer-events-none fixed right-4 bottom-4 z-toast flex w-80 flex-col gap-2" aria-live="polite">
      {items.map((item) => {
        const Icon = toastIcons[item.tone];
        return (
          <div
            key={item.id}
            role={item.tone === "danger" ? "alert" : "status"}
            onMouseEnter={() => toasts.hold(item.id)}
            onMouseLeave={() => toasts.release(item.id)}
            className="pointer-events-auto flex animate-pop-in gap-2.5 rounded-popover bg-elevated p-3 shadow-popover"
          >
            <Icon size={16} className={cn("mt-px shrink-0", toastColors[item.tone])} />
            <div className="min-w-0 flex-1">
              <div className="text-[13px] font-medium text-fg [overflow-wrap:anywhere]">{item.title}</div>
              {/* Long words, such as addresses, wrap inside the toast. */}
              {item.description && (
                <div className="mt-0.5 max-h-40 overflow-y-auto text-xs text-fg-muted [overflow-wrap:anywhere]">
                  {item.description}
                </div>
              )}
              {item.action && (
                <Button
                  size="sm"
                  variant="ghost"
                  className="-ml-2 mt-1 text-primary hover:text-primary"
                  onClick={() => {
                    item.action?.onClick();
                    toasts.dismiss(item.id);
                  }}
                >
                  {item.action.label}
                </Button>
              )}
            </div>
            <IconButton
              label={closeLabel}
              noTooltip
              size="sm"
              icon={<X size={14} />}
              onClick={() => toasts.dismiss(item.id)}
              className="-mt-1 -mr-1"
            />
          </div>
        );
      })}
    </div>,
    document.body,
  );
}
