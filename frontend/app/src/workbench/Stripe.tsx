import { IconButton, cn, toast, type MenuEntry } from "@devforge/ui";
import { Ellipsis } from "lucide-react";
import { useLayoutEffect, useRef, useState, type MouseEvent } from "react";
import { useTranslation } from "react-i18next";

import { menuPoint, openMenu } from "../chrome/contextMenu.tsx";
import { errorText } from "../errors.ts";
import { pluginText } from "../i18n.ts";
import { openSettings, saveSetting, useSettings } from "../settings/store.ts";
import { ToolWindowIcon } from "./icons.tsx";
import { choicesOf, fitted } from "./stripe.ts";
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

/** The space between two buttons, around them all, and at least between top and bottom. */
const GAP = 4;
const PADDING = 12;
const APART = 32;

/** The column of tool window buttons along a window edge. */
export function Stripe({ side, top, bottom, layout, onToggle }: StripeProps) {
  const { t } = useTranslation();
  const bar = useRef<HTMLElement>(null);
  const [room, setRoom] = useState(Number.POSITIVE_INFINITY);
  const choices = choicesOf(useSettings((state) => state.values["appearance.toolWindowButtons"]));
  useLayoutEffect(() => {
    const nav = bar.current;
    if (!nav) return;
    const measure = () => {
      const each = (nav.querySelector("button")?.offsetHeight ?? 32) + GAP;
      setRoom(Math.max(2, Math.floor((nav.clientHeight - PADDING - APART) / each)));
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(nav);
    return () => observer.disconnect();
  }, []);

  const isOpen = (window: ToolWindow) => layout[window.anchor].open === window.id;
  const shown = fitted(top, bottom, choices, isOpen, room);
  const choose: MenuEntry = { kind: "item", id: "choose", label: t("workbench.chooseButtons"), onSelect: () => openSettings("appearance") };
  const hide = (window: ToolWindow) =>
    void saveSetting("appearance.toolWindowButtons", { ...choices, [window.id]: false }).catch((reason: unknown) =>
      toast({ title: errorText(reason), tone: "danger" }),
    );
  const more = (event: MouseEvent<HTMLButtonElement>) => {
    const box = event.currentTarget.getBoundingClientRect();
    openMenu({ x: side === "left" ? box.right + 4 : box.left, y: box.top }, [
      ...shown.rest.map((window): MenuEntry => ({
        kind: "item",
        id: window.id,
        label: pluginText(window.plugin, window.title),
        onSelect: () => onToggle(window),
      })),
      { kind: "separator" },
      choose,
    ]);
  };
  const button = (window: ToolWindow) => {
    const title = pluginText(window.plugin, window.title);
    return (
      <IconButton
        key={window.id}
        label={title}
        size="lg"
        active={isOpen(window)}
        onClick={() => onToggle(window)}
        onContextMenu={(event) => {
          event.preventDefault();
          openMenu(menuPoint(event), [
            { kind: "item", id: "hide", label: t("workbench.hideButton"), onSelect: () => hide(window) },
            choose,
          ]);
        }}
        icon={<ToolWindowIcon name={window.icon} title={title} />}
      />
    );
  };
  return (
    <nav
      ref={bar}
      aria-label={side === "left" ? t("workbench.leftStripe") : t("workbench.rightStripe")}
      className={cn(
        "flex min-h-0 w-10 shrink-0 flex-col items-center justify-between overflow-hidden bg-chrome py-1.5",
        side === "left" ? "border-r border-border" : "border-l border-border",
      )}
    >
      <div className="flex shrink-0 flex-col items-center gap-1">
        {shown.top.map(button)}
        {shown.rest.length > 0 && <IconButton label={t("workbench.moreWindows")} size="lg" onClick={more} icon={<Ellipsis size={16} strokeWidth={1.75} />} />}
      </div>
      <div className="flex shrink-0 flex-col items-center gap-1">{shown.bottom.map(button)}</div>
    </nav>
  );
}
