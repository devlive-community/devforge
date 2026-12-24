import { IconButton, cn } from "@devforge/ui";
import { useTranslation } from "react-i18next";

import { pluginText } from "../i18n.ts";
import { ToolWindowIcon } from "./icons.tsx";
import type { Layout, ToolWindow } from "./types.ts";

export interface StripeProps {
  side: "left" | "right";
  /** Buttons at the top of the stripe. */
  top: ToolWindow[];
  /** Buttons at the bottom of the stripe. */
  bottom: ToolWindow[];
  layout: Layout;
  onToggle(window: ToolWindow): void;
}

/** The column of tool window buttons along a window edge. */
export function Stripe({ side, top, bottom, layout, onToggle }: StripeProps) {
  const { t } = useTranslation();
  const button = (window: ToolWindow) => {
    const title = pluginText(window.plugin, window.title);
    return (
      <IconButton
        key={window.id}
        label={title}
        size="lg"
        active={layout[window.anchor].open === window.id}
        onClick={() => onToggle(window)}
        icon={<ToolWindowIcon name={window.icon} title={title} />}
      />
    );
  };
  return (
    <nav
      aria-label={side === "left" ? t("workbench.leftStripe") : t("workbench.rightStripe")}
      className={cn(
        // More buttons than fit are scrolled to; a bar would cover half of them.
        "flex min-h-0 w-10 shrink-0 flex-col items-center justify-between gap-1 overflow-y-auto bg-chrome py-1.5 [scrollbar-width:none]",
        side === "left" ? "border-r border-border" : "border-l border-border",
      )}
    >
      <div className="flex shrink-0 flex-col items-center gap-1">{top.map(button)}</div>
      <div className="flex shrink-0 flex-col items-center gap-1">{bottom.map(button)}</div>
    </nav>
  );
}
