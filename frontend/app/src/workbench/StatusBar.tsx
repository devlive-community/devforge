import { Tooltip } from "@devforge/ui";
import { useTranslation } from "react-i18next";

import { FileFormat } from "../editor/FileFormat.tsx";
import { pluginText } from "../i18n.ts";
import { IndexStatus } from "../indexing/IndexStatus.tsx";
import { Notices } from "../notices/Notices.tsx";
import { TasksIndicator } from "../tasks/TasksIndicator.tsx";
import { PluginModule } from "./PluginModule.tsx";
import type { StatusBarWidget } from "./types.ts";

function Widget({ widget }: { widget: StatusBarWidget }) {
  const text = (
    <span className="truncate rounded-control px-1.5 py-0.5 text-fg-muted">{pluginText(widget.plugin, widget.text)}</span>
  );
  if (widget.module) {
    // The plugin draws it; its text shows until then.
    return (
      <div className="flex min-w-0 items-center text-fg-muted">
        <PluginModule plugin={widget.plugin} module={widget.module} version={widget.version ?? ""} fallback={text} />
      </div>
    );
  }
  return widget.tooltip ? <Tooltip content={pluginText(widget.plugin, widget.tooltip)} placement="top">{text}</Tooltip> : text;
}

/** The strip along the bottom of the window: the widgets plugins contribute, the indexing, and background tasks. */
export function StatusBar({ widgets }: { widgets: StatusBarWidget[] }) {
  const { t } = useTranslation();
  const side = (alignment: StatusBarWidget["alignment"]) =>
    widgets.filter((widget) => widget.alignment === alignment).map((widget) => <Widget key={widget.id} widget={widget} />);
  return (
    <footer
      aria-label={t("workbench.statusBar")}
      className="flex h-6 shrink-0 items-center justify-between gap-2 border-t border-border bg-chrome px-2 text-xs"
    >
      <div className="flex min-w-0 items-center gap-1">{side("left")}</div>
      <div className="flex min-w-0 items-center gap-1">
        <FileFormat />
        {side("right")}
        <IndexStatus />
        <TasksIndicator />
        <Notices />
      </div>
    </footer>
  );
}
