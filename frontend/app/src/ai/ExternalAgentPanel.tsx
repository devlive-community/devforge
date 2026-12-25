// The external agent tool window: an agent set up in the AI settings started in the workspace
// over the Agent Client Protocol, what it says and does, the calls it asks about, and the
// files it changed, which can be taken back together.

import { Badge, Button, ConfirmDialog, Empty, IconButton, ScrollArea, Select, Spinner, Textarea, cn } from "@devforge/ui";
import { Cable, FileDiff, Power, RotateCcw, Send, Settings, Square } from "lucide-react";
import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { useTranslation } from "react-i18next";

import { showDiff } from "../diff/store.ts";
import { openSettings } from "../settings/store.ts";
import type { Item, ToolContent } from "./acpModel.ts";
import {
  answerAcp,
  cancelAcp,
  loadAcp,
  promptAcp,
  startAcp,
  stopAcp,
  undoAcp,
  useAcp,
  type Permission,
} from "./acpStore.ts";
import { Task } from "./AgentPanel.tsx";
import { Prose } from "./ChatPanel.tsx";
import { fileDrop } from "./files.ts";

const STATUS_TONES = {
  pending: "neutral",
  in_progress: "primary",
  completed: "success",
  failed: "danger",
} as const;

function Diff({ content }: { content: ToolContent }) {
  const { t } = useTranslation();
  const path = content.path ?? "";
  const name = path.split(/[\\/]/).pop() ?? path;
  return (
    <button
      type="button"
      className="flex items-center gap-1 self-start text-xs text-primary hover:underline"
      onClick={() =>
        showDiff({
          title: name,
          left: { title: t("ai.agent.review.before"), text: content.oldText ?? "" },
          right: { title: t("ai.agent.review.after"), text: content.newText ?? "" },
        })
      }
    >
      <FileDiff size={12} />
      {name}
    </button>
  );
}

function ToolCard({ item }: { item: Extract<Item, { kind: "tool" }> }) {
  const { t } = useTranslation();
  return (
    <div className="flex flex-col gap-1 rounded-md border border-border px-2.5 py-1.5">
      <div className="flex items-center gap-2">
        <span className="min-w-0 flex-1 truncate text-xs font-medium text-fg">{item.title || item.toolKind}</span>
        {item.status === "in_progress" ? <Spinner className="size-3" /> : null}
        <Badge tone={STATUS_TONES[item.status] ?? "neutral"}>{t(`ai.acp.status.${item.status}` as never)}</Badge>
      </div>
      {item.content.map((content, i) =>
        content.type === "diff" ? (
          <Diff key={i} content={content} />
        ) : content.type === "content" && content.content?.type === "text" && content.content.text ? (
          <pre key={i} className="max-h-40 overflow-auto font-mono text-[11px] whitespace-pre-wrap text-fg-muted">
            {content.content.text}
          </pre>
        ) : null,
      )}
    </div>
  );
}

function PermissionCard({ permission }: { permission: Permission }) {
  const { t } = useTranslation();
  return (
    <div className="flex flex-col gap-2 rounded-md border border-warning bg-warning-soft px-3 py-2">
      <p className="text-xs text-fg">{t("ai.acp.asks", { title: permission.toolCall.title ?? "" })}</p>
      <div className="flex flex-wrap gap-1.5">
        {permission.options.map((option) => (
          <Button
            key={option.optionId}
            size="sm"
            variant={option.kind.startsWith("allow") ? "primary" : "secondary"}
            onClick={() => void answerAcp(permission.request, option.optionId)}
          >
            {option.name}
          </Button>
        ))}
      </div>
    </div>
  );
}

function Transcript({ items }: { items: Item[] }) {
  return (
    <>
      {items.map((item, i) => {
        switch (item.kind) {
          case "user":
            return <Task key={i} text={item.text} />;
          case "message":
            return item.thought ? (
              <p key={i} className="text-xs whitespace-pre-wrap text-fg-subtle italic">
                {item.text}
              </p>
            ) : (
              <div key={i} className="text-[13px] text-fg">
                <Prose text={item.text} />
              </div>
            );
          case "tool":
            return <ToolCard key={item.id} item={item} />;
          case "plan":
            return (
              <ul key={i} className="flex flex-col gap-0.5 rounded-md bg-hover px-3 py-2 text-xs">
                {item.entries.map((entry, n) => (
                  <li key={n} className={cn("text-fg", entry.status === "completed" && "text-fg-muted line-through")}>
                    {entry.content}
                  </li>
                ))}
              </ul>
            );
        }
      })}
    </>
  );
}

export function ExternalAgentPanel() {
  const { t } = useTranslation();
  const { loaded, agents, session, starting, busy, items, permissions, changed } = useAcp();
  const [agent, setAgent] = useState<string | null>(null);
  const [text, setText] = useState("");
  const [undoing, setUndoing] = useState(false);
  const [taking, setTaking] = useState(false);
  const end = useRef<HTMLDivElement>(null);

  useEffect(() => {
    void loadAcp();
  }, []);
  useEffect(() => {
    end.current?.scrollIntoView({ block: "end" });
  }, [items, permissions]);

  const send = async () => {
    const task = text.trim();
    if (task && (await promptAcp(task))) setText("");
  };
  const onKey = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
      event.preventDefault();
      void send();
    }
  };

  if (!loaded) {
    return (
      <div className="flex min-h-0 flex-1 items-center justify-center">
        <Spinner />
      </div>
    );
  }

  if (!session) {
    const chosen = agent ?? agents[0] ?? null;
    return (
      <div className="flex min-h-0 flex-1 flex-col items-center justify-center gap-3 p-4">
        <Empty
          icon={<Cable size={24} strokeWidth={1.5} />}
          title={t("ai.acp.emptyTitle")}
          description={agents.length ? t("ai.acp.emptyHint") : t("ai.acp.noAgents")}
        />
        {agents.length ? (
          <div className="flex w-full max-w-xs items-center gap-2">
            <div className="min-w-0 flex-1">
              <Select size="sm" value={chosen} onValueChange={(next: string) => setAgent(next)} options={agents.map((a) => ({ value: a, label: a }))} />
            </div>
            <Button size="sm" disabled={!chosen || starting} onClick={() => chosen && void startAcp(chosen)}>
              {starting ? <Spinner className="size-3" /> : <Power size={12} />}
              {t("ai.acp.start")}
            </Button>
          </div>
        ) : null}
        <Button size="sm" variant="secondary" onClick={() => openSettings("ai#tools")}>
          <Settings size={12} />
          {t("ai.acp.settings")}
        </Button>
      </div>
    );
  }

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="flex shrink-0 items-center gap-2 border-b border-border px-3 py-1">
        <span className="min-w-0 flex-1 truncate text-xs text-fg-muted">{session.title ?? session.agent}</span>
        <IconButton
          size="sm"
          label={t("ai.acp.undo", { count: changed.length })}
          icon={<RotateCcw size={14} />}
          disabled={changed.length === 0 || busy}
          onClick={() => setUndoing(true)}
        />
        <IconButton size="sm" label={t("ai.acp.stopSession")} icon={<Power size={14} />} onClick={() => void stopAcp()} />
      </div>
      <ScrollArea className="min-h-0 flex-1">
        <div className="flex flex-col gap-3 p-3">
          <Transcript items={items} />
          {permissions.map((permission) => (
            <PermissionCard key={permission.request} permission={permission} />
          ))}
          {busy && !permissions.length ? <Spinner className="size-3" /> : null}
          <div ref={end} />
        </div>
      </ScrollArea>
      <div {...fileDrop(setText, { mentions: false })} className="flex shrink-0 flex-col gap-1.5 border-t border-border p-2">
        <Textarea
          rows={3}
          value={text}
          onValueChange={setText}
          onKeyDown={onKey}
          placeholder={t("ai.acp.placeholder")}
          aria-label={t("ai.acp.task")}
        />
        <div className="flex items-center justify-end gap-2">
          {busy ? (
            <Button size="sm" variant="secondary" onClick={() => void cancelAcp()}>
              <Square size={12} />
              {t("ai.chat.stop")}
            </Button>
          ) : (
            <Button size="sm" disabled={!text.trim()} onClick={() => void send()}>
              <Send size={12} />
              {t("ai.agent.start")}
            </Button>
          )}
        </div>
      </div>
      <ConfirmDialog
        open={undoing}
        onOpenChange={setUndoing}
        title={t("ai.acp.undoTitle")}
        message={t("ai.acp.undoHint", { count: changed.length })}
        confirmLabel={t("ai.acp.undoConfirm")}
        cancelLabel={t("common.cancel")}
        closeLabel={t("common.close")}
        danger
        busy={taking}
        onConfirm={() => {
          setTaking(true);
          void undoAcp().finally(() => {
            setTaking(false);
            setUndoing(false);
          });
        }}
      />
    </div>
  );
}
