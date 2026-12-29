// An agent of another maker in the Agent window, working in the workspace: what it says and
// does, the calls it asks about, and the files it changed, which can be taken back together.

import { Badge, Button, ConfirmDialog, Empty, IconButton, ScrollArea, Spinner, Textarea, cn } from "@devforge/ui";
import { Bot, FileDiff, History, Plus, RotateCcw, Send, Square } from "lucide-react";
import { useEffect, useRef, useState, type KeyboardEvent, type MouseEvent } from "react";
import { useTranslation } from "react-i18next";

import { openMenu } from "../chrome/contextMenu.tsx";
import { showDiff } from "../diff/store.ts";
import { openSettings, useSettings } from "../settings/store.ts";
import type { Item, ToolContent } from "./acpModel.ts";
import { answerAcp, cancelAcp, earlierTalks, promptAcp, replyAcp, resumeAcp, stopAcp, talkOf, undoAcp, useAcp, type Agent, type Permission } from "./acpStore.ts";
import { Task } from "./AgentPanel.tsx";
import { Prose } from "./ChatPanel.tsx";
import { fileDrop } from "./files.ts";
import { Questions } from "./Questions.tsx";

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

function PermissionCard({ agent, permission }: { agent: string; permission: Permission }) {
  const { t } = useTranslation();
  if (permission.questions) return <Questions questions={permission.questions} onAnswer={(answers) => void replyAcp(agent, permission.request, answers)} />;
  return (
    <div className="flex flex-col gap-2 rounded-md border border-warning bg-warning-soft px-3 py-2">
      <p className="text-xs text-fg">{t("ai.acp.asks", { title: permission.toolCall.title ?? "" })}</p>
      <div className="flex flex-wrap gap-1.5">
        {permission.options.map((option) => (
          <Button
            key={option.optionId}
            size="sm"
            variant={option.kind.startsWith("allow") ? "primary" : "secondary"}
            onClick={() => void answerAcp(agent, permission.request, option.optionId)}
          >
            {option.name ?? t(`ai.acp.option.${option.kind}`)}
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

export function ExternalAgentPanel({ agent }: { agent: Agent }) {
  const { t, i18n } = useTranslation();
  const { session, starting, busy, items, permissions, changed } = useAcp((state) => talkOf(state, agent.id));
  const [text, setText] = useState("");
  const [undoing, setUndoing] = useState(false);
  const [taking, setTaking] = useState(false);
  const end = useRef<HTMLDivElement>(null);
  const working = busy || starting;
  const takeable = Object.values(changed).filter(Boolean).length;
  const lost = Object.entries(changed).flatMap(([path, kept]) => (kept ? [] : [path]));

  useEffect(() => {
    end.current?.scrollIntoView({ block: "end" });
  }, [items, permissions]);

  const reads = useSettings((state) => state.values["ai.agentHistory"] === true);
  const [listing, setListing] = useState(false);
  const showEarlier = async (event: MouseEvent<HTMLElement>) => {
    const box = event.currentTarget.getBoundingClientRect();
    const at = { x: box.left, y: box.bottom + 2 };
    if (!reads) {
      return openMenu(at, [{ kind: "item", id: "allow", label: t("ai.acp.history.allow"), onSelect: () => openSettings("ai#tools") }]);
    }
    setListing(true);
    const found = await earlierTalks(agent.id);
    setListing(false);
    if (!found) return;
    openMenu(
      at,
      found.length
        ? found.map(({ id, title, updated }) => ({
            kind: "item",
            id,
            label: title,
            shortcut: updated === null ? undefined : new Date(updated).toLocaleDateString(i18n.language),
            onSelect: () => void resumeAcp(agent.id, id),
          }))
        : [{ kind: "item", id: "none", label: t("ai.acp.history.none"), disabled: true, onSelect: () => {} }],
    );
  };

  const send = async () => {
    const task = text.trim();
    if (task && !working && (await promptAcp(agent.id, task))) setText("");
  };
  const onKey = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
      event.preventDefault();
      void send();
    }
  };

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="flex shrink-0 items-center gap-1 border-b border-border px-2 py-1">
        <span className="min-w-0 flex-1 truncate px-1 text-xs text-fg-muted">{t(session === null ? "ai.acp.idle" : busy ? "ai.acp.working" : "ai.acp.ready")}</span>
        <IconButton
          size="sm"
          label={t("ai.acp.undo", { count: takeable })}
          icon={<RotateCcw size={14} />}
          disabled={takeable === 0 || busy}
          onClick={() => setUndoing(true)}
        />
        <IconButton
          size="sm"
          label={t("ai.acp.history.open")}
          icon={listing ? <Spinner className="size-3" /> : <History size={14} />}
          disabled={working || listing}
          onClick={(event) => void showEarlier(event)}
        />
        <IconButton size="sm" label={t("ai.acp.stopSession")} icon={<Plus size={14} />} disabled={starting || (session === null && !items.length)} onClick={() => void stopAcp(agent.id)} />
      </div>
      <ScrollArea className="min-h-0 flex-1">
        <div className="flex flex-col gap-3 p-3">
          {!items.length && !starting ? (
            <Empty icon={<Bot size={24} strokeWidth={1.5} />} title={agent.name} description={t("ai.acp.emptyHint", { name: agent.name })} />
          ) : null}
          <Transcript items={items} />
          {permissions.map((permission) => (
            <PermissionCard key={permission.request} agent={agent.id} permission={permission} />
          ))}
          {lost.length ? <p className="text-xs text-warning">{t("ai.acp.lost", { files: lost.join(", ") })}</p> : null}
          {starting ? (
            <p role="status" className="flex items-center gap-2 text-xs text-fg-muted">
              <Spinner className="size-3" />
              {t("ai.acp.starting", { name: agent.name })}
            </p>
          ) : null}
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
            <Button size="sm" variant="secondary" onClick={() => void cancelAcp(agent.id)}>
              <Square size={12} />
              {t("ai.chat.stop")}
            </Button>
          ) : (
            <Button size="sm" disabled={!text.trim() || starting} onClick={() => void send()}>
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
        message={t("ai.acp.undoHint", { count: takeable })}
        confirmLabel={t("ai.acp.undoConfirm")}
        cancelLabel={t("common.cancel")}
        closeLabel={t("common.close")}
        danger
        busy={taking}
        onConfirm={() => {
          setTaking(true);
          void undoAcp(agent.id).finally(() => {
            setTaking(false);
            setUndoing(false);
          });
        }}
      />
    </div>
  );
}
