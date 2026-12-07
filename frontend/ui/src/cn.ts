import { clsx, type ClassValue } from "clsx";
import { extendTailwindMerge } from "tailwind-merge";

/** tailwind-merge that knows the token utilities, so `bg-surface` and `bg-hover` conflict. */
const merge = extendTailwindMerge({
  extend: {
    theme: {
      color: [
        "bg",
        "surface",
        "surface-2",
        "elevated",
        "chrome",
        "overlay",
        "fg",
        "fg-muted",
        "fg-subtle",
        "fg-on-primary",
        "border",
        "border-strong",
        "ring",
        "hover",
        "active",
        "primary",
        "primary-hover",
        "primary-soft",
        "success",
        "success-soft",
        "warning",
        "warning-soft",
        "danger",
        "danger-hover",
        "danger-soft",
        "info",
        "info-soft",
      ],
      radius: ["control", "popover", "card"],
      shadow: ["card", "popover", "modal"],
      spacing: ["control-sm", "control-md", "control-lg"],
    },
  },
});

/** Joins class names and resolves Tailwind conflicts (the last one wins). */
export function cn(...inputs: ClassValue[]): string {
  return merge(clsx(inputs));
}
