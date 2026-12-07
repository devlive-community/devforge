import { Button, Empty, Modal, cn } from "@devforge/ui";
import { FileText } from "lucide-react";
import { useRef, type PointerEvent } from "react";
import { useTranslation } from "react-i18next";

import { EditorPane } from "./EditorPane.tsx";
import { TabBar } from "./TabBar.tsx";
import type { Node } from "./layout.ts";
import { focusEditorGroup, resizeSplit, resolvePendingClose, useEditor } from "./store.ts";

function GroupView({ id }: { id: string }) {
  const { t } = useTranslation();
  const group = useEditor((state) => state.layout.groups[id]);
  const focused = useEditor((state) => state.layout.activeGroup === id);
  if (!group) return null;
  return (
    <section
      aria-label={t("editor.group")}
      onPointerDownCapture={() => {
        if (!focused) focusEditorGroup(id);
      }}
      className="flex min-h-0 min-w-0 flex-1 flex-col bg-surface"
    >
      {group.tabs.length > 0 && <TabBar group={group} focused={focused} />}
      {group.tabs.map((tab) => (
        <EditorPane key={tab.key} tab={tab} visible={tab.key === group.active} focus={focused} />
      ))}
      {group.tabs.length === 0 && (
        <div className="flex flex-1 items-center justify-center bg-bg">
          <Empty icon={<FileText size={32} strokeWidth={1.5} />} title={t("editor.empty")} description={t("editor.emptyHint")} />
        </div>
      )}
    </section>
  );
}

function SplitHandle({ id, direction, ratio }: { id: string; direction: "row" | "column"; ratio: number }) {
  const { t } = useTranslation();
  const handle = useRef<HTMLDivElement>(null);
  const row = direction === "row";
  const move = (event: PointerEvent<HTMLDivElement>) => {
    const box = handle.current?.parentElement?.getBoundingClientRect();
    if (!box || !event.currentTarget.hasPointerCapture(event.pointerId)) return;
    resizeSplit(id, row ? (event.clientX - box.left) / box.width : (event.clientY - box.top) / box.height);
  };
  return (
    <div
      ref={handle}
      role="separator"
      tabIndex={0}
      aria-label={t("workbench.resize")}
      aria-orientation={row ? "vertical" : "horizontal"}
      aria-valuenow={Math.round(ratio * 100)}
      onPointerDown={(event) => event.currentTarget.setPointerCapture(event.pointerId)}
      onPointerMove={move}
      onKeyDown={(event) => {
        const step = event.key === (row ? "ArrowLeft" : "ArrowUp") ? -0.05 : event.key === (row ? "ArrowRight" : "ArrowDown") ? 0.05 : 0;
        if (step === 0) return;
        event.preventDefault();
        resizeSplit(id, ratio + step);
      }}
      className={cn(
        "relative z-10 shrink-0 bg-border outline-none transition-colors duration-150 hover:bg-primary focus-visible:bg-primary",
        "before:absolute before:content-['']",
        row ? "w-px cursor-col-resize before:inset-y-0 before:-right-1 before:-left-1" : "h-px cursor-row-resize before:inset-x-0 before:-top-1 before:-bottom-1",
      )}
    />
  );
}

function NodeView({ node }: { node: Node }) {
  if (node.kind === "group") return <GroupView id={node.id} />;
  const row = node.direction === "row";
  return (
    <div className={cn("flex min-h-0 min-w-0 flex-1", row ? "flex-row" : "flex-col")}>
      <div className="flex min-h-0 min-w-0" style={{ flex: `${node.ratio} 1 0` }}>
        <NodeView node={node.first} />
      </div>
      <SplitHandle id={node.id} direction={node.direction} ratio={node.ratio} />
      <div className="flex min-h-0 min-w-0" style={{ flex: `${1 - node.ratio} 1 0` }}>
        <NodeView node={node.second} />
      </div>
    </div>
  );
}

/** The editor area: groups of tabs, split side by side or one above the other. */
export function EditorArea() {
  const { t } = useTranslation();
  const root = useEditor((state) => state.layout.root);
  const pending = useEditor((state) => state.pendingClose);
  return (
    <div className="flex min-h-0 min-w-0 flex-1">
      <NodeView node={root} />
      <Modal
        open={pending !== null}
        onOpenChange={(open) => {
          if (!open) void resolvePendingClose("cancel");
        }}
        title={t("editor.unsavedTitle", { name: pending?.tab.document.name ?? "" })}
        description={t("editor.unsavedHint")}
        closeLabel={t("common.close")}
        size="sm"
        footer={
          <>
            <Button variant="ghost" onClick={() => void resolvePendingClose("cancel")}>
              {t("common.cancel")}
            </Button>
            <Button variant="outline" onClick={() => void resolvePendingClose("discard")}>
              {t("editor.discard")}
            </Button>
            <Button variant="primary" onClick={() => void resolvePendingClose("save")}>
              {t("editor.save")}
            </Button>
          </>
        }
      />
    </div>
  );
}
