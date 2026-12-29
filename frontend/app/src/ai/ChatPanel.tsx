// The AI chat tool window: a conversation with the chat role's model, its context and the
// request log.

import { Button, Empty, IconButton, ScrollArea, Select, Spinner, Textarea, cn } from "@devforge/ui";
import { Plus, ScrollText, Send, Sparkles, Square, Trash2 } from "lucide-react";
import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { useTranslation } from "react-i18next";

import { openSettings } from "../settings/store.ts";
import { AuditDialog } from "./AuditDialog.tsx";
import { placeIn } from "./fileNames.ts";
import { useMentioning } from "./MentionList.tsx";
import { fileDrop, openPlace } from "./files.ts";
import { Markdown } from "./Markdown.tsx";
import { Said } from "./Said.tsx";
import type { Tokens } from "./agentModel.ts";
import { sent } from "./agentRoutes.ts";
import { draftBlocks, questionText, type Block } from "./model.ts";
import { LivePace, PaceText } from "./Pace.tsx";
import {
  ask,
  deleteConversation,
  loadChat,
  openConversation,
  refreshRoute,
  setAuditOpen,
  stop,
  useChat,
  type ChatMessage,
} from "./store.ts";

/** A model's text, read as Markdown. */
export function Prose({ text }: { text: string }) {
  return <Markdown text={text} />;
}

function Blocks({ blocks }: { blocks: Block[] }) {
  const { t } = useTranslation();
  return (
    <div className="flex flex-col gap-2">
      {blocks.map((block, i) =>
        block.type === "text" ? (
          <Prose key={i} text={block.text} />
        ) : block.type === "thinking" && block.text ? (
          <details key={i} className="rounded-md bg-hover px-2 py-1 text-xs text-fg-muted">
            <summary className="cursor-pointer select-none">{t("ai.chat.thinking")}</summary>
            <p className="mt-1 whitespace-pre-wrap">{block.text}</p>
          </details>
        ) : null,
      )}
    </div>
  );
}

interface ContextMeta {
  kind: string;
  title: string;
  truncated?: boolean;
}

function QuestionMeta({ meta }: { meta: Record<string, unknown> | null }) {
  const { t } = useTranslation();
  const context = (meta?.context as ContextMeta[] | undefined) ?? [];
  const dropped = (meta?.dropped as unknown[] | undefined) ?? [];
  const blocked = (meta?.blocked as string[] | undefined) ?? [];
  if (!context.length && !dropped.length && !blocked.length) return null;
  return (
    <div className="flex flex-wrap gap-1 text-[11px] text-fg-muted">
      {context.map((item, i) => {
        const text = `@${item.title}${item.truncated ? ` · ${t("ai.chat.truncated")}` : ""}`;
        if (item.kind !== "file" && item.kind !== "selection") {
          return (
            <span key={i} className="rounded bg-hover px-1.5 py-0.5" title={item.kind}>
              {text}
            </span>
          );
        }
        return (
          <button
            key={i}
            type="button"
            title={t("ai.files.open")}
            onClick={() => void openPlace(placeIn(item.title) ?? { name: item.title })}
            className="cursor-pointer rounded bg-hover px-1.5 py-0.5 hover:text-fg hover:underline focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
          >
            {text}
          </button>
        );
      })}
      {dropped.length > 0 && (
        <span className="rounded bg-warning-soft px-1.5 py-0.5">{t("ai.chat.dropped", { count: dropped.length })}</span>
      )}
      {blocked.map((path) => (
        <span key={path} className="rounded bg-warning-soft px-1.5 py-0.5">
          {t("ai.chat.blocked", { path })}
        </span>
      ))}
    </div>
  );
}

function AnswerMeta({ meta }: { meta: Record<string, unknown> | null }) {
  const { t } = useTranslation();
  if (!meta) return null;
  const told = meta.usage as Partial<Tokens> | undefined;
  const usage: Tokens = { input: told?.input ?? 0, output: told?.output ?? 0, cacheRead: told?.cacheRead ?? 0, cacheWrite: told?.cacheWrite ?? 0 };
  const timed = typeof meta.ms === "number" ? [{ ms: meta.ms, usage, ...(typeof meta.first === "number" ? { first: meta.first } : {}) }] : [];
  const redactions = Object.values((meta.redactions as Record<string, number> | undefined) ?? {}).reduce((a, b) => a + b, 0);
  return (
    <div className="flex flex-wrap gap-x-2 text-[11px] text-fg-subtle">
      <span>{String(meta.model ?? "")}</span>
      {sent(usage) ? <span>{t("ai.chat.tokens", { input: sent(usage), output: usage.output })}</span> : null}
      {sent(usage) ? <PaceText requests={timed} usage={usage} /> : null}
      {meta.stopped ? <span>{t("ai.chat.stopped")}</span> : null}
      {meta.fellBackFrom ? <span>{t("ai.chat.fellBack", { model: String(meta.fellBackFrom) })}</span> : null}
      {redactions > 0 ? <span className="text-warning">{t("ai.chat.redacted", { count: redactions })}</span> : null}
    </div>
  );
}

function Message({ message }: { message: ChatMessage }) {
  if (message.role === "user") {
    return (
      <div className="flex flex-col items-end gap-1">
        <div className="max-w-[90%] rounded-lg bg-primary-soft px-3 py-2 text-[13px] text-fg">
          <Said text={questionText(message.content)} />
        </div>
        <QuestionMeta meta={message.meta} />
      </div>
    );
  }
  return (
    <div className="flex flex-col gap-1 text-[13px] text-fg">
      <Blocks blocks={message.content} />
      <AnswerMeta meta={message.meta} />
    </div>
  );
}

export function ChatPanel() {
  const { t } = useTranslation();
  const { conversations, current, messages, draft, running, mentions, route, loaded, auditOpen } = useChat();
  const [text, setText] = useState("");
  const [sending, setSending] = useState(false);
  const end = useRef<HTMLDivElement>(null);
  const composing = useRef<HTMLDivElement>(null);
  const mentioning = useMentioning(composing, text, setText);
  const busy = current !== null && running.includes(current);

  useEffect(() => {
    void loadChat();
  }, []);
  useEffect(() => {
    end.current?.scrollIntoView({ block: "end" });
  }, [messages, draft]);

  const send = async () => {
    if (!text.trim() || busy || sending) return;
    // What the question mentions is gathered first, which can take a while.
    setSending(true);
    try {
      if (await ask(text)) setText("");
    } finally {
      setSending(false);
    }
  };
  const onKey = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (mentioning.onKey(event)) return;
    if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) {
      event.preventDefault();
      void send();
    }
  };
  const insert = (mention: string, argument: boolean) => {
    setText((before) => `${before}${before && !/\s$/.test(before) ? " " : ""}@${mention}${argument ? ":" : " "}`);
  };

  if (!loaded) {
    return (
      <div className="flex min-h-0 flex-1 items-center justify-center">
        <Spinner />
      </div>
    );
  }
  if (!route) {
    return (
      <div className="flex min-h-0 flex-1 flex-col items-center justify-center gap-3 p-4">
        <Empty icon={<Sparkles size={24} strokeWidth={1.5} />} title={t("ai.chat.noModel")} description={t("ai.chat.noModelHint")} />
        <div className="flex gap-2">
          <Button size="sm" onClick={() => openSettings("ai")}>
            {t("ai.chat.chooseModel")}
          </Button>
          <Button size="sm" variant="ghost" onClick={() => void refreshRoute()}>
            {t("ai.chat.recheck")}
          </Button>
        </div>
      </div>
    );
  }

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="flex shrink-0 items-center gap-1 border-b border-border px-2 py-1">
        <div className="min-w-0 flex-1">
          <Select
            size="sm"
            value={current}
            placeholder={t("ai.chat.newConversation")}
            onValueChange={(id: number) => void openConversation(id)}
            options={conversations.map((c) => ({ value: c.id, label: c.title }))}
          />
        </div>
        <IconButton size="sm" label={t("ai.chat.new")} icon={<Plus size={14} />} onClick={() => void openConversation(null)} />
        <IconButton
          size="sm"
          label={t("ai.chat.delete")}
          icon={<Trash2 size={14} />}
          disabled={current === null}
          onClick={() => current !== null && void deleteConversation(current)}
        />
        <IconButton size="sm" label={t("ai.audit.title")} icon={<ScrollText size={14} />} onClick={() => setAuditOpen(true)} />
      </div>
      <ScrollArea className="min-h-0 flex-1">
        <div className="flex flex-col gap-4 p-3">
          {messages.length === 0 && !draft ? (
            <p className="py-8 text-center text-xs text-fg-muted">{t("ai.chat.empty", { model: route.model })}</p>
          ) : null}
          {messages.map((message) => (
            <Message key={message.id} message={message} />
          ))}
          {busy && draft ? (
            <div className="flex flex-col gap-1 text-[13px] text-fg">
              {Object.keys(draft.blocks).length ? <Blocks blocks={draftBlocks(draft)} /> : <Spinner />}
              <span className="text-[11px] text-fg-subtle">
                <LivePace draft={draft} />
              </span>
            </div>
          ) : null}
          <div ref={end} />
        </div>
      </ScrollArea>
      {mentioning.list}
      <div ref={composing} {...fileDrop(setText, { mentions: true })} className="flex shrink-0 flex-col gap-1.5 border-t border-border p-2">
        <div className="flex flex-wrap gap-1">
          {mentions.map((m) => (
            <button
              key={m.mention}
              type="button"
              className={cn(
                "rounded px-1.5 py-0.5 text-[11px] text-fg-muted hover:bg-hover hover:text-fg",
                "focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring",
              )}
              onClick={() => insert(m.mention, Boolean(m.argument))}
            >
              @{m.mention}
            </button>
          ))}
        </div>
        <Textarea
          rows={3}
          value={text}
          onValueChange={setText}
          onKeyDown={onKey}
          onSelect={mentioning.onSelect}
          onBlur={mentioning.onSelect}
          placeholder={t("ai.chat.placeholder")}
          aria-label={t("ai.chat.question")}
        />
        <div className="flex items-center justify-between gap-2">
          <span className="truncate text-[11px] text-fg-subtle">{route.model}</span>
          {busy ? (
            <Button size="sm" variant="secondary" onClick={() => void stop()}>
              <Square size={12} />
              {t("ai.chat.stop")}
            </Button>
          ) : (
            <Button size="sm" loading={sending} disabled={!text.trim()} onClick={() => void send()}>
              <Send size={12} />
              {t("ai.chat.send")}
            </Button>
          )}
        </div>
      </div>
      <AuditDialog open={auditOpen} onOpenChange={setAuditOpen} />
    </div>
  );
}
