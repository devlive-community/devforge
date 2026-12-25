import { useRef, type ReactNode } from "react";
import { useTranslation } from "react-i18next";

import { TitleBar } from "../chrome/TitleBar.tsx";
import { NoticeBar } from "../notices/NoticeBar.tsx";
import { StatusBar } from "./StatusBar.tsx";
import { Splitter } from "./Splitter.tsx";
import { Stripe } from "./Stripe.tsx";
import { ToolWindowPanel } from "./ToolWindowPanel.tsx";
import { close, onAnchor, resize, toggle } from "./layout.ts";
import { useWorkbench } from "./store.ts";
import type { Anchor } from "./types.ts";

/** Space the editor area keeps however large the panels are dragged. */
const EDITOR_MIN_WIDTH = 240;
const EDITOR_MIN_HEIGHT = 120;

/**
 * The main window: title bar, tool window stripes on the left and right, panels around the
 * editor area, and the status bar. The left stripe also holds the bottom panel's windows.
 */
export function Workbench({ title, host, actions, children }: { title: string; host?: string | undefined; actions?: ReactNode; children: ReactNode }) {
  const { t } = useTranslation();
  const { toolWindows, statusBarWidgets, layout, setLayout, unfocused } = useWorkbench();
  // In focus mode only the editors stay, and a window opened meanwhile.
  const around = unfocused === null;
  const area = useRef<HTMLDivElement>(null);

  const room = (anchor: Anchor) => {
    const box = area.current?.getBoundingClientRect();
    if (!box) return Number.POSITIVE_INFINITY;
    if (anchor === "bottom") return box.height - EDITOR_MIN_HEIGHT;
    const other = anchor === "left" ? layout.right : layout.left;
    return box.width - (other.open ? other.size : 0) - EDITOR_MIN_WIDTH;
  };

  const panel = (anchor: Anchor) => {
    const open = layout[anchor].open;
    const window = open ? toolWindows.find((w) => w.id === open) : undefined;
    if (!window) return null;
    const size = layout[anchor].size;
    const body = (
      <div
        className="min-h-0 min-w-0 shrink-0 overflow-hidden"
        style={anchor === "bottom" ? { height: size } : { width: size }}
      >
        <ToolWindowPanel window={window} onHide={() => setLayout(close(layout, anchor))} />
      </div>
    );
    const splitter = (
      <Splitter
        anchor={anchor}
        size={size}
        label={t("workbench.resize")}
        onResize={(next, commit) => setLayout(resize(layout, anchor, next, room(anchor)), commit)}
      />
    );
    return anchor === "left" ? (
      <>
        {body}
        {splitter}
      </>
    ) : (
      <>
        {splitter}
        {body}
      </>
    );
  };

  const onToggle = (window: (typeof toolWindows)[number]) => setLayout(toggle(layout, window));

  return (
    <div className="flex h-full flex-col">
      <TitleBar title={title} host={host} actions={actions} />
      <div className="flex min-h-0 flex-1">
        {around && <Stripe
          side="left"
          top={onAnchor(toolWindows, "left")}
          bottom={onAnchor(toolWindows, "bottom")}
          layout={layout}
          onToggle={onToggle}
        />}
        <div ref={area} className="flex min-w-0 flex-1 flex-col">
          <div className="flex min-h-0 flex-1">
            {panel("left")}
            <div className="flex min-w-0 flex-1 flex-col">
              <NoticeBar />
              <main className="flex min-h-0 min-w-0 flex-1 bg-bg">{children}</main>
            </div>
            {panel("right")}
          </div>
          {panel("bottom")}
        </div>
        {around && <Stripe side="right" top={onAnchor(toolWindows, "right")} bottom={[]} layout={layout} onToggle={onToggle} />}
      </div>
      {around && <StatusBar widgets={statusBarWidgets} />}
    </div>
  );
}
