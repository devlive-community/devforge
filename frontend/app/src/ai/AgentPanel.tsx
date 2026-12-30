// The agent tool window: a session's tasks, each call the agent makes with what became of it,
// the calls waiting for the user, plans to carry out and the review of what the session changed.

import { Button, Checkbox, Empty, IconButton, Input, ScrollArea, Select, Spinner, Textarea, cn, toast } from "@devforge/ui";
import {
  Bot,
  Check,
  Copy,
  Download,
  CircleAlert,
  CircleSlash,
  FileDiff,
  FilePen,
  GitFork,
  Globe,
  Minimize2,
  Pencil,
  Plug,
  Plus,
  Search,
  Send,
  Square,
  SquareTerminal,
  Trash2,
  X,
  ListTree,
  Target,
} from "lucide-react";
import { Fragment, useEffect, useMemo, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { useTranslation } from "react-i18next";

import { BackgroundBar, BackgroundList } from "./AgentBackground.tsx";
import { AgentChanges } from "./AgentChanges.tsx";
import { openAt } from "./agentChanges.ts";
import { AgentReview } from "./AgentReview.tsx";
import { AgentTasks } from "./AgentTasks.tsx";
import { titleOf } from "./backgroundModel.ts";
import { useBackground } from "./backgroundStore.ts";
import { inserted, mentionOf, within } from "./fileNames.ts";
import { fileDrop } from "./files.ts";
import { takeHandover, useHandover } from "./handover.ts";
import { picturesIn, urlOf, type Picture } from "./images.ts";
import { PictureButton, PictureList, addPictures } from "./Pictures.tsx";
import { Said } from "./Said.tsx";
import { sent } from "./agentRoutes.ts";
import { moneyText, pricesOf, spentOn, usageOf } from "./prices.ts";
import { MOST_TEXTS, textOf, type AttachedText } from "./texts.ts";
import { ModelChoice } from "./ModelChoice.tsx";
import { useMentioning } from "./MentionList.tsx";
import { SessionList } from "./SessionList.tsx";
import { SlashList } from "./SlashList.tsx";
import { McpDialog } from "./McpDialog.tsx";
import { ContextMeter } from "./ContextMeter.tsx";
import { Elapsed } from "./Elapsed.tsx";
import { LivePace, paceParts, usePaceTexts } from "./Pace.tsx";
import { lastRequests } from "./pace.ts";
import { TraceDialog } from "./TraceDialog.tsx";
import { beganAt } from "./trace.ts";
import { openMcp } from "./mcpStore.ts";
import {
  callsOf,
  detailOf,
  editOf,
  failedHooks,
  hooksOf,
  isContext,
  goalOf,
  isNote,
  isSummary,
  modesListed,
  interrupted,
  keepsTasks,
  meantBy,
  notRun,
  onlyResults,
  placeOf,
  resultsOf,
  summarizing,
  slashMatches,
  summary,
  trailOf,
  waitingOf,
  type CallState,
  type Outcome,
  type Risk,
  type SlashEntry,
  type Step,
} from "./agentModel.ts";
import { useSettings } from "../settings/store.ts";
import {
  answer,
  cancelRun,
  deleteSession,
  loadAgent,
  openReview,
  openSession,
  sayMore,
  setMode,
  agentFolder,
  promptEntries,
  slashEntries,
  exportSession,
  forkSession,
  startTask,
  type Session,
  takeUnsaid,
  useAgent,
  type AgentMessage,
  type Mode,
} from "./agentStore.ts";
import { Prose } from "./ChatPanel.tsx";
import { LimitCard } from "./LimitCard.tsx";
import { draftBlocks } from "./model.ts";
import { answersOf, asksUser, questionsOf } from "./questions.ts";
import { Questions } from "./Questions.tsx";
import { asksLimit } from "./spending.ts";
import { workspace } from "./store.ts";

const RISK_ICONS: Record<Risk, ReactNode> = {
  read: <Search size={12} />,
  edit: <FilePen size={12} />,
  execute: <SquareTerminal size={12} />,
  network: <Globe size={12} />,
};

/** What the agent asks the user: to answer, or as it was answered. */
function AskCard({ state, onAnswer }: { state: CallState; onAnswer?: boolean }) {
  const { t } = useTranslation();
  const { call, decision, answer: given, outcome } = state;
  if (decision === "ask" && !given && !outcome && onAnswer) {
    return <Questions questions={questionsOf(call)} onAnswer={(answers) => void answer(call.id, { answer: "reply", answers })} />;
  }
  const answers = answersOf(outcome);
  return (
    <dl className="flex flex-col gap-1.5 rounded-md border border-border bg-bg px-2.5 py-2 text-xs">
      {(answers ?? questionsOf(call).map(({ question }) => ({ question, answers: null }))).map((one, i) => (
        <div key={i} className="flex flex-col gap-0.5">
          <dt className="break-words whitespace-pre-wrap text-fg-muted">{one.question}</dt>
          <dd className={cn("break-words whitespace-pre-wrap", one.answers?.length ? "text-fg" : "text-fg-subtle")}>
            {one.answers === null ? t(given ? "ai.questions.answered" : "ai.questions.unanswered") : one.answers.length ? one.answers.join(", ") : t("ai.questions.skipped")}
          </dd>
        </div>
      ))}
    </dl>
  );
}

function CallCard(props: { state: CallState; onAnswer?: boolean }) {
  if (asksLimit(props.state.call.name)) return props.onAnswer ? <LimitCard state={props.state} /> : null;
  return asksUser(props.state.call.name) ? <AskCard {...props} /> : <ToolCall {...props} />;
}

/** A call: what it acts on, its state, and its result or the user's answer to give. */
function ToolCall({ state, onAnswer }: { state: CallState; onAnswer?: boolean }) {
  const { t } = useTranslation();
  const [reason, setReason] = useState("");
  const [denying, setDenying] = useState(false);
  const { call, decision, answer: given, outcome } = state;
  const edit = editOf(call);
  const detail = detailOf(call);
  const waiting = decision === "ask" && !given && !outcome;
  // Where to look at it in the editor, once it is done.
  const place = outcome && !outcome.isError ? placeOf(call) : null;
  const root = workspace();
  const status = waiting ? (
    <span className="text-warning">{t("ai.agent.call.waiting")}</span>
  ) : decision === "deny" && (state.held?.blocked || !notRun(outcome)) ? (
    <span className="flex items-center gap-1 text-fg-muted">
      <CircleSlash size={12} />
      {t(state.held?.blocked ? "ai.agent.call.blocked" : "ai.agent.call.notAllowed")}
    </span>
  ) : given?.answer === "deny" ? (
    <span className="flex items-center gap-1 text-fg-muted">
      <X size={12} />
      {t("ai.agent.call.declined")}
    </span>
  ) : notRun(outcome) ? (
    <span className="flex items-center gap-1 text-fg-muted">
      <CircleSlash size={12} />
      {t("ai.agent.call.notRun")}
    </span>
  ) : interrupted(outcome) ? (
    <span className="flex items-center gap-1 text-fg-muted">
      <CircleSlash size={12} />
      {t("ai.agent.call.stopped")}
    </span>
  ) : outcome?.isError ? (
    <span className="flex items-center gap-1 text-danger">
      <CircleAlert size={12} />
      {t("ai.agent.call.failed")}
    </span>
  ) : outcome ? (
    <Check size={12} className="text-fg-muted" />
  ) : (
    <Spinner className="size-3" />
  );
  return (
    <div className={cn("rounded-md border border-border bg-bg text-xs", waiting && "border-warning")}>
      <div className={cn("flex items-center gap-2 px-2 py-1.5", waiting && "flex-wrap")}>
        <span className="text-fg-muted" title={t(`ai.agent.risk.${call.risk}`)}>
          {RISK_ICONS[call.risk]}
        </span>
        <span className={cn("font-mono text-fg", waiting && "flex-1")}>{call.name}</span>
        {place && root ? (
          <button
            type="button"
            title={t("ai.agent.changes.show")}
            onClick={() => void openAt(`${root}/${place.path}`, place.text)}
            className="min-w-0 flex-1 truncate rounded text-left font-mono text-fg-muted hover:text-fg hover:underline focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
          >
            {summary(call.name, call.input)}
          </button>
        ) : (
          <span
            className={cn("min-w-0 font-mono", waiting ? "order-last basis-full break-words whitespace-pre-wrap text-fg" : "flex-1 truncate text-fg-muted")}
            title={summary(call.name, call.input)}
          >
            {summary(call.name, call.input)}
          </span>
        )}
        {waiting ? null : <Elapsed from={onAnswer || state.to !== undefined ? state.from : undefined} to={state.to} />}
        {status}
      </div>
      {state.by ? (
        <div className="border-t border-border px-2 py-1.5 text-fg-muted">
          {t(waiting ? "ai.agent.call.by" : "ai.agent.call.madeBy")} <span className="text-fg">{state.by.title}</span>
        </div>
      ) : null}
      {state.held && (waiting || state.held.blocked) ? (
        <div className="border-t border-border px-2 py-1.5 text-fg-muted">
          {t(state.held.blocked ? "ai.agent.call.heldBlocked" : "ai.agent.call.heldAsked")} <span className="font-mono text-fg">{state.held.command}</span>
          {state.held.reason ? <pre className="mt-1 max-h-32 overflow-auto whitespace-pre-wrap text-fg">{state.held.reason}</pre> : null}
        </div>
      ) : null}
      {edit && (waiting || !outcome?.isError) ? (
        <div className="grid grid-cols-2 gap-px border-t border-border bg-border font-mono text-[11px]">
          <pre className="max-h-40 overflow-auto bg-danger-soft p-2 whitespace-pre-wrap text-fg">{edit.before}</pre>
          <pre className="max-h-40 overflow-auto bg-success-soft p-2 whitespace-pre-wrap text-fg">{edit.after}</pre>
        </div>
      ) : null}
      {state.subs ? (
        <ul className="flex flex-col gap-0.5 border-t border-border px-2 py-1.5">
          {state.subs.filter(Boolean).map((sub, i) => (
            <li key={i} className="flex items-center gap-1.5">
              <span role="img" aria-label={t(`ai.agent.sub.${sub.state}`)} className="flex w-3 shrink-0 justify-center">
                {sub.state === "running" && !outcome && onAnswer ? (
                  <Spinner className="size-3" />
                ) : sub.state === "done" ? (
                  <Check size={12} className="text-success" />
                ) : (
                  <CircleSlash size={12} className="text-fg-muted" />
                )}
              </span>
              <span className="min-w-0 flex-1 truncate text-fg" title={sub.title}>
                {sub.title}
              </span>
              {sub.doing && sub.state === "running" && !outcome && onAnswer ? <span className="shrink-0 font-mono text-fg-muted">{sub.doing}</span> : null}
              <Elapsed from={onAnswer || sub.to !== undefined ? sub.from : undefined} to={sub.to ?? state.to} />
            </li>
          ))}
        </ul>
      ) : null}
      {state.theirs ? (
        <ul aria-label={t("ai.agent.sub.changes")} className="flex flex-col gap-1.5 border-t border-border p-2">
          {state.theirs.map((their) => (
            <li key={their.call.id}>
              <ToolCall state={their} onAnswer={Boolean(onAnswer) && !outcome} />
            </li>
          ))}
        </ul>
      ) : null}
      {waiting && detail !== null ? (
        <pre className="max-h-60 overflow-auto border-t border-border p-2 font-mono text-[11px] break-words whitespace-pre-wrap text-fg">{detail}</pre>
      ) : null}
      {waiting && onAnswer ? (
        <div className="flex flex-col gap-1.5 border-t border-border p-2">
          {denying ? (
            <div className="flex items-center gap-1.5">
              <input
                autoFocus
                value={reason}
                onChange={(event) => setReason(event.target.value)}
                placeholder={t("ai.agent.call.reason")}
                aria-label={t("ai.agent.call.reason")}
                className="h-7 min-w-0 flex-1 rounded-md border border-border bg-surface px-2 text-xs text-fg focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
                onKeyDown={(event) => {
                  if (event.key === "Enter") void answer(call.id, { answer: "deny", reason });
                }}
              />
              <Button size="sm" variant="danger" onClick={() => void answer(call.id, { answer: "deny", reason })}>
                {t("ai.agent.call.deny")}
              </Button>
            </div>
          ) : (
            <div className="flex flex-wrap items-center gap-1.5">
              <Button size="sm" onClick={() => void answer(call.id, { answer: "approve" })}>
                {t("ai.agent.call.approve")}
              </Button>
              {/* A sub-agent's changes are approved one by one. */}
              {state.by ? null : (
                <Button size="sm" variant="secondary" onClick={() => void answer(call.id, { answer: "approve" }, true)}>
                  {t("ai.agent.call.approveAll", { tool: call.name })}
                </Button>
              )}
              <Button size="sm" variant="ghost" onClick={() => setDenying(true)}>
                {t("ai.agent.call.deny")}
              </Button>
            </div>
          )}
        </div>
      ) : null}
      {outcome?.pictures?.length ? (
        <div className="flex flex-wrap gap-1 border-t border-border p-2">
          {outcome.pictures.map((picture, i) => (
            <img key={i} src={urlOf(picture)} alt={t("ai.agent.seen")} className="max-h-64 max-w-full rounded-md border border-border" />
          ))}
        </div>
      ) : null}
      {outcome && !waiting ? (
        <details className="border-t border-border">
          <summary className="cursor-pointer px-2 py-1 text-fg-muted select-none">{t("ai.agent.call.result")}</summary>
          <pre className="max-h-48 overflow-auto px-2 pb-2 font-mono text-[11px] whitespace-pre-wrap text-fg-muted">
            {outcome.content}
          </pre>
        </details>
      ) : null}
    </div>
  );
}

export function Task({ text, notes, pictures, onEdit }: { text: string; notes?: string[]; pictures?: Picture[]; onEdit?: (() => void) | undefined }) {
  const { t } = useTranslation();
  return (
    <div className="group flex flex-col items-end gap-1">
      {notes?.map((note, i) => (
        <p key={i} className="max-w-[90%] rounded bg-hover px-2 py-1 text-[11px] whitespace-pre-wrap text-fg-muted">
          {note}
        </p>
      ))}
      {pictures?.length ? (
        <div className="flex max-w-[90%] flex-wrap justify-end gap-1">
          {pictures.map((picture, i) => (
            <img key={i} src={urlOf(picture)} alt={t("ai.agent.picture")} className="max-h-40 max-w-full rounded-md border border-border" />
          ))}
        </div>
      ) : null}
      {text ? (
        <div className="flex max-w-[90%] items-center gap-1">
          {onEdit ? (
            <IconButton
              size="sm"
              label={t("ai.agent.edit.title")}
              icon={<Pencil size={12} />}
              className="opacity-0 group-hover:opacity-100 focus-visible:opacity-100"
              onClick={onEdit}
            />
          ) : null}
          <div className="min-w-0 rounded-lg bg-primary-soft px-3 py-2 text-[13px] text-fg">
            <Said text={text} />
          </div>
        </div>
      ) : null}
    </div>
  );
}

/** An earlier message being changed; sent, it takes the place of that one and of what followed. */
function EditTask({ message, text, pictures, changed, onDone }: { message: number; text: string; pictures: Picture[]; changed: boolean; onDone: () => void }) {
  const { t } = useTranslation();
  const [words, setWords] = useState(text);
  const [undo, setUndo] = useState(false);
  const [sending, setSending] = useState(false);
  const send = async () => {
    if (!words.trim() || sending) return;
    setSending(true);
    const started = await startTask(words, undefined, pictures, { message, undo: changed && undo });
    setSending(false);
    if (started) onDone();
  };
  return (
    <div role="group" aria-label={t("ai.agent.edit.title")} className="flex flex-col gap-2 rounded-lg border border-border p-2">
      <Textarea
        autoFocus
        aria-label={t("ai.agent.edit.text")}
        rows={3}
        value={words}
        onValueChange={setWords}
        onKeyDown={(event) => {
          if (event.nativeEvent.isComposing) return;
          if (event.key === "Escape") onDone();
          if (event.key === "Enter" && !event.shiftKey) {
            event.preventDefault();
            void send();
          }
        }}
      />
      <p className="text-[11px] text-fg-muted">{t("ai.agent.edit.hint")}</p>
      {changed ? <Checkbox checked={undo} onCheckedChange={setUndo} label={t("ai.agent.edit.undo")} /> : null}
      <div className="flex justify-end gap-1.5">
        <Button size="sm" variant="ghost" onClick={onDone}>
          {t("common.cancel")}
        </Button>
        <Button size="sm" variant="primary" disabled={!words.trim() || sending} onClick={() => void send()}>
          {t("ai.agent.edit.send")}
        </Button>
      </div>
    </div>
  );
}

/** A saved call the session's steps do not tell of. */
function savedCall(id: string, name: string, input: unknown, outcome: Outcome | undefined): CallState {
  const call = { id, name, input, risk: "read" as const };
  return outcome ? { call, decision: "allow", outcome } : { call, decision: "allow" };
}

/** The saved part of the session: tasks, the agent's words and its calls. */
function Saved({ messages, calls, editable }: { messages: AgentMessage[]; calls: Map<string, CallState>; editable: boolean }) {
  const { t } = useTranslation();
  const [editing, setEditing] = useState<number | null>(null);
  const taken = useAgent((s) => s.taken);
  // What the session took over from another is that one's to take back.
  const changedAfter = (from: number) =>
    messages.slice(Math.max(from, taken)).some((message) =>
      message.content.some((block) => {
        const call = block.type === "toolUse" ? calls.get(block.id) : undefined;
        return call?.call.risk === "edit" && call.outcome && !call.outcome.isError;
      }),
    );
  const results = useMemo(() => resultsOf(messages), [messages]);
  return (
    <>
      {messages.map((message, i) => {
        if (message.role === "user") {
          const texts = message.content.flatMap((b) => (b.type === "text" && !isContext(b.text) ? [b.text] : []));
          const summaries = texts.filter(isSummary);
          const notes = texts.filter(isNote).map((note) => {
            const failed = failedHooks(note);
            return failed === null ? note : `${t("ai.agent.hook.told")}\n${failed}`;
          });
          const task = texts.filter((text) => !isNote(text) && !isSummary(text)).join("\n");
          if (onlyResults(message.content) && !notes.length) return null;
          return (
            <Fragment key={i}>
              {summaries.map((text, j) => (
                <details key={j} className="rounded-md bg-hover px-2 py-1 text-xs text-fg-muted">
                  <summary className="cursor-pointer select-none">{t("ai.agent.summarized")}</summary>
                  <p className="mt-1 whitespace-pre-wrap break-words">{text}</p>
                </details>
              ))}
              {task || notes.length ? (
                editable && editing === i ? (
                  <EditTask
                    message={i}
                    text={task}
                    pictures={message.content.filter((b) => b.type === "image")}
                    changed={changedAfter(i)}
                    onDone={() => setEditing(null)}
                  />
                ) : (
                  <Task
                    text={task}
                    notes={notes}
                    pictures={message.content.filter((b) => b.type === "image")}
                    onEdit={editable && task ? () => setEditing(i) : undefined}
                  />
                )
              ) : null}
            </Fragment>
          );
        }
        const said = message.content.map((block) => block.type === "text" && block.text.trim() !== "").lastIndexOf(true);
        return (
          <div key={i} className="group flex flex-col gap-2 text-[13px] text-fg">
            {message.content.map((block, j) =>
              block.type === "text" && block.text.trim() ? (
                <div key={j} className="flex min-w-0 flex-col">
                  <Prose text={block.text} />
                  {/* Below the words it copies, not over what else the message has. */}
                  {j === said ? (
                    <div className="mt-0.5 -mb-1 -ml-1 flex opacity-0 group-hover:opacity-100 focus-within:opacity-100">
                      <CopyAnswer message={message} />
                      {editable ? (
                        <IconButton size="sm" label={t("ai.agent.fork")} icon={<GitFork size={12} />} onClick={() => void forkSession(i + 1)} />
                      ) : null}
                    </div>
                  ) : null}
                </div>
              ) : block.type === "thinking" && block.text ? (
                <details key={j} className="rounded-md bg-hover px-2 py-1 text-xs text-fg-muted">
                  <summary className="cursor-pointer select-none">{t("ai.chat.thinking")}</summary>
                  <p className="mt-1 whitespace-pre-wrap">{block.text}</p>
                </details>
              ) : block.type === "toolUse" && !keepsTasks(block.name) ? (
                <CallCard
                  key={j}
                  state={calls.get(block.id) ?? savedCall(block.id, meantBy(block).name, meantBy(block).input, results.get(block.id))}
                />
              ) : null,
            )}
          </div>
        );
      })}
    </>
  );
}

/** Copies what the agent said in `message`, as the Markdown it wrote. */
function CopyAnswer({ message }: { message: AgentMessage }) {
  const { t } = useTranslation();
  const [copied, setCopied] = useState(false);
  const text = message.content.flatMap((block) => (block.type === "text" && block.text.trim() ? [block.text.trim()] : [])).join("\n\n");
  useEffect(() => {
    if (!copied) return undefined;
    const timer = setTimeout(() => setCopied(false), 1500);
    return () => clearTimeout(timer);
  }, [copied]);
  if (!text) return null;
  return (
    <IconButton
      size="sm"
      label={t(copied ? "ai.agent.copied" : "ai.agent.copy")}
      icon={copied ? <Check size={12} /> : <Copy size={12} />}
      onClick={() => void navigator.clipboard.writeText(text).then(() => setCopied(true))}
    />
  );
}

/** What the session took: its last task, and all of them once there were more. A background task's session is not listed: its steps tell. */
function UsageLine({ session, steps }: { session: Session | undefined; steps: readonly Step[] }) {
  const { t, i18n } = useTranslation();
  const prices = useSettings((state) => state.values["ai.prices"]);
  const usage = useMemo(() => session?.usage ?? usageOf(steps), [session, steps]);
  const spent = useMemo(() => spentOn(steps, pricesOf(prices)), [steps, prices]);
  const requests = useMemo(() => lastRequests(steps), [steps]);
  const texts = usePaceTexts();
  if (!sent(usage.total)) return null;
  const short = new Intl.NumberFormat(i18n.language, { notation: "compact", maximumFractionDigits: 1 });
  const told = ({ last, total }: Session["usage"], which: "last" | "total") => {
    const one = which === "last" ? last : total;
    return t(`ai.agent.usage.${which}`, { input: short.format(sent(one)), output: short.format(one.output) });
  };
  const more = sent(usage.total) > sent(usage.last);
  const cached = usage.total.cacheRead;
  // In one line, what matters most first: the rest is in the tip where the panel is narrow.
  const line = [
    told(usage, "last"),
    ...paceParts(texts, requests, usage.last),
    ...(more ? [told(usage, "total")] : []),
    ...(spent ? [t("ai.agent.usage.cost", { amount: moneyText(spent, i18n.language) })] : []),
  ].join(" · ");
  return (
    <p className="truncate text-[11px] text-fg-subtle tabular-nums" title={cached ? `${line}\n${t("ai.agent.usage.cached", { count: short.format(cached) })}` : line}>
      {line}
    </p>
  );
}

export function AgentPanel() {
  const { t } = useTranslation();
  const { sessions, current, messages, steps, task, draft, queued, unsaid, running, modes, mode, autoProblem, loaded, review } = useAgent();
  const behind = useBackground((state) => state.tasks);
  // The background task whose session is shown.
  const shown = current === null ? undefined : behind.find((one) => one.session === current);
  const [text, setText] = useState("");
  const [sending, setSending] = useState(false);
  const [tracing, setTracing] = useState(false);
  // The command that has to succeed before the task is done; null while none is asked for.
  const [goal, setGoal] = useState<string | null>(null);
  const [pictures, setPictures] = useState<Picture[]>([]);
  const [texts, setTexts] = useState<AttachedText[]>([]);
  const [entries, setEntries] = useState<SlashEntry[]>([]);
  const [folder, setFolder] = useState(".devforge");
  const [active, setActive] = useState(0);
  const [closed, setClosed] = useState(false);
  const files = useRef<HTMLInputElement>(null);
  const composing = useRef<HTMLDivElement>(null);
  const mentioning = useMentioning(composing, text, setText);
  const end = useRef<HTMLDivElement>(null);
  const busy = current !== null && running.includes(current);
  const session = sessions.find((s) => s.id === current);
  const reaches = !busy && (mode === "edit" || mode === "auto");
  const reached = goalOf(steps);

  useEffect(() => {
    void loadAgent();
  }, []);
  useEffect(() => {
    end.current?.scrollIntoView({ block: "end" });
  }, [messages, steps, draft, queued]);
  // What the run ended without goes back to be sent again or changed.
  useEffect(() => {
    const left = current === null ? undefined : takeUnsaid(current);
    if (left) setText((typed) => (typed.trim() ? `${left}\n${typed}` : left));
  }, [current, unsaid]);
  // What was handed over from elsewhere, such as a page of a document.
  const handed = useHandover((state) => state.waiting);
  useEffect(() => {
    if (!loaded) return;
    for (const { files: given, path } of takeHandover()) {
      if (given?.length) void attach(given);
      const inside = path === undefined ? null : within(workspace() ?? "", path);
      if (inside) setText((typed) => inserted(typed, mentionOf("file", inside), typed.length, typed.length).text);
      composing.current?.querySelector("textarea")?.focus();
    }
  }, [handed, loaded]);

  const calls = useMemo(() => new Map(callsOf(steps).map((c) => [c.call.id, c])), [steps]);
  const saved = useMemo(() => {
    const ids = new Set<string>();
    const texts = new Set<string>();
    for (const message of messages) {
      for (const block of message.content) {
        if (block.type === "toolUse") ids.add(block.id);
        else if (block.type === "text" && message.role === "user") texts.add(block.text);
      }
    }
    return { ids, texts };
  }, [messages]);
  const trail = useMemo(() => trailOf(steps, saved.ids, saved.texts), [steps, saved]);
  const waiting = waitingOf(trail.flatMap((part) => (part.kind === "call" ? [part.state] : [])));
  const available = modes.filter((m) => m.available).map((m) => m.mode);
  const lastAnswer = [...messages].reverse().find((m) => m.role === "assistant");
  const planned =
    !busy && session?.mode === "plan" && session.finish === "done" && lastAnswer?.content.some((b) => b.type === "text");

  // Read anew each time a slash is typed: they are files the user may just have written.
  const slashed = text.startsWith("/");
  useEffect(() => {
    setClosed(false);
    if (!slashed) return;
    // Told together, so the list has its last words from the start.
    let left = false;
    void Promise.all([slashEntries(), agentFolder()]).then(([found, named]) => {
      if (left) return;
      setFolder(named);
      setEntries(found);
      // Servers may have to be started first: what is there already does not wait for them.
      void promptEntries().then((prompts) => {
        if (!left && prompts.length > 0) setEntries([...found, ...prompts]);
      });
    });
    return () => {
      left = true;
    };
  }, [slashed]);
  const matches = closed ? [] : slashMatches(text, entries);
  // Shown while a name is typed, also when nothing has it: what can be typed is said there.
  const listing = !closed && entries.length > 0 && /^\/[^\s/]*$/.test(text);
  const chosen = Math.min(active, Math.max(0, matches.length - 1));
  const pick = (entry: SlashEntry) => {
    setText(`/${entry.name} `);
    setActive(0);
  };

  const attach = async (found: File[]) => {
    const [images, others] = [found.filter((file) => file.type.startsWith("image/")), found.filter((file) => !file.type.startsWith("image/"))];
    const written = (await Promise.all(others.map(textOf))).filter((text) => text !== null);
    if (written.length < others.length) toast({ title: t("ai.agent.textUnreadable"), tone: "warning" });
    setTexts((now) => {
      const all = [...now.filter((one) => !written.some((text) => text.name === one.name)), ...written];
      if (all.length > MOST_TEXTS) toast({ title: t("ai.agent.textMost", { count: MOST_TEXTS }), tone: "warning" });
      return all.slice(0, MOST_TEXTS);
    });
    await addPictures(images, setPictures);
  };

  const send = async () => {
    if (!text.trim() || sending) return;
    // What the task mentions is gathered first, which can take a while.
    setSending(true);
    try {
      if (await (busy ? sayMore(text, pictures, texts) : startTask(text, undefined, pictures, undefined, texts, reaches ? (goal ?? "").trim() : ""))) {
        setText("");
        setPictures([]);
        setTexts([]);
        setGoal((now) => now?.trim() || null);
      }
    } finally {
      setSending(false);
    }
  };
  const onKey = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (mentioning.onKey(event)) return;
    const entry = matches[chosen];
    if (entry && !event.nativeEvent.isComposing) {
      if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        event.preventDefault();
        setActive((chosen + (event.key === "ArrowDown" ? 1 : matches.length - 1)) % matches.length);
        return;
      }
      // The whole name typed: Enter sends it.
      if (event.key === "Tab" || (event.key === "Enter" && !event.shiftKey && text !== `/${entry.name}`)) {
        event.preventDefault();
        pick(entry);
        return;
      }
      if (event.key === "Escape") {
        event.preventDefault();
        setClosed(true);
        return;
      }
    }
    if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) {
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

  const composer = (
    <>
      {listing ? <SlashList entries={matches} folder={folder} active={chosen} onPick={pick} /> : mentioning.list}
      <div
        ref={composing}
        {...fileDrop(setText, { mentions: true, onFiles: (found) => void attach(found) })}
        className="flex shrink-0 flex-col gap-1.5 border-t border-border p-2"
        onPaste={(event) => {
          const found = picturesIn(event.clipboardData);
          if (!found.length) return;
          event.preventDefault();
          void attach(found);
        }}
      >
        {texts.length ? (
          <ul aria-label={t("ai.agent.texts")} className="flex flex-wrap gap-1">
            {texts.map(({ name }) => (
              <li key={name} className="flex max-w-full items-center gap-1 rounded-md border border-border bg-surface px-1.5 py-0.5 text-xs text-fg-muted">
                <span className="truncate" title={name}>
                  {name}
                </span>
                <button
                  type="button"
                  aria-label={t("ai.agent.textRemove", { name })}
                  onClick={() => setTexts((now) => now.filter((one) => one.name !== name))}
                  className="rounded-sm text-fg-subtle hover:text-fg focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
                >
                  <X size={10} />
                </button>
              </li>
            ))}
          </ul>
        ) : null}
        <PictureList pictures={pictures} onRemove={(at) => setPictures((now) => now.filter((_, i) => i !== at))} />
        <Textarea
          rows={3}
          value={text}
          onValueChange={setText}
          onKeyDown={onKey}
          onSelect={mentioning.onSelect}
          onBlur={mentioning.onSelect}
          placeholder={t(busy ? "ai.agent.placeholderMore" : "ai.agent.placeholder")}
          aria-label={t("ai.agent.task")}
        />
        {reaches && goal !== null ? (
          <div className="flex items-center gap-1">
            <Input
              size="sm"
              // Only when it was just opened: it comes back when a task ends, wherever the user is by then.
              autoFocus={goal === ""}
              value={goal}
              onValueChange={setGoal}
              placeholder={t("ai.agent.goal.example")}
              aria-label={t("ai.agent.goal.command")}
              className="min-w-0 flex-1 font-mono"
            />
            <IconButton size="sm" label={t("ai.agent.goal.remove")} icon={<X size={12} />} onClick={() => setGoal(null)} />
          </div>
        ) : null}
        <ModelChoice disabled={busy} />
        <ContextMeter steps={steps} />
        <div className="flex items-center gap-1.5">
          <PictureButton onFiles={(found) => void attach(found)} />
          {reaches ? (
            <IconButton
              size="sm"
              label={t("ai.agent.goal.open")}
              icon={<Target size={14} />}
              active={goal !== null}
              aria-pressed={goal !== null}
              onClick={() => setGoal((now) => (now === null ? "" : null))}
            />
          ) : null}
          <div className="mr-auto w-40 min-w-0">
            <Select
              size="sm"
              value={busy && session ? session.mode : mode}
              onValueChange={setMode}
              disabled={busy}
              options={modesListed(modes, autoProblem !== null).map((m) => {
                const label = t(`ai.agent.modes.${m.mode}`);
                return { value: m.mode, label: m.available || (m.mode === "auto" && autoProblem) ? label : t("ai.agent.modeOff", { mode: label }) };
              })}
            />
          </div>
          {busy ? (
            <div className="flex items-center gap-1.5">
              <IconButton size="sm" label={t("ai.agent.background.move")} icon={<Minimize2 size={14} />} onClick={() => void openSession(null)} />
              <Button size="sm" variant="secondary" onClick={() => void cancelRun()}>
                <Square size={12} />
                {t("ai.chat.stop")}
              </Button>
              <Button size="sm" loading={sending} disabled={!text.trim()} onClick={() => void send()}>
                <Send size={12} />
                {t("ai.agent.add")}
              </Button>
            </div>
          ) : (
            <Button size="sm" loading={sending} disabled={!text.trim()} onClick={() => void send()}>
              <Send size={12} />
              {t("ai.agent.start")}
            </Button>
          )}
        </div>
      </div>
    </>
  );

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="flex shrink-0 items-center gap-1 border-b border-border px-2 py-1">
        <div className="min-w-0 flex-1">
          <SessionList />
        </div>
        <IconButton size="sm" label={t("ai.agent.new")} icon={<Plus size={14} />} onClick={() => void openSession(null)} />
        <IconButton
          size="sm"
          label={t("ai.agent.review.open")}
          icon={<FileDiff size={14} />}
          disabled={current === null || busy || shown !== undefined}
          onClick={() => void openReview()}
        />
        <IconButton
          size="sm"
          label={t("ai.agent.export.title")}
          icon={<Download size={14} />}
          disabled={!messages.length || busy}
          onClick={() => void exportSession()}
        />
        <IconButton size="sm" label={t("ai.agent.trace.open")} icon={<ListTree size={14} />} disabled={!steps.length} onClick={() => setTracing(true)} />
        <IconButton size="sm" label={t("ai.mcp.open")} icon={<Plug size={14} />} onClick={() => void openMcp()} />
        <IconButton
          size="sm"
          label={t("ai.agent.delete")}
          icon={<Trash2 size={14} />}
          disabled={current === null || busy || shown !== undefined}
          onClick={() => current !== null && void deleteSession(current)}
        />
      </div>
      <ScrollArea className="min-h-0 flex-1">
        <div className="flex flex-col gap-3 p-3">
          {messages.length === 0 && !task ? (
            <Empty icon={<Bot size={24} strokeWidth={1.5} />} title={t("ai.agent.emptyTitle")} description={t("ai.agent.emptyHint")} />
          ) : null}
          {current === null ? <BackgroundList onOpen={(session) => void openSession(session)} /> : null}
          <Saved key={current} messages={messages} calls={calls} editable={!busy && shown === undefined} />
          {busy && task && !messages.some((m) => m.role === "user" && m.content.some((b) => b.type === "text" && b.text === task)) ? (
            <Task text={task} />
          ) : null}
          {trail.map((part, i) =>
            part.kind === "call" ? <CallCard key={part.state.call.id} state={part.state} onAnswer /> : <Task key={`said ${i}`} text={part.text} />,
          )}
          {hooksOf(steps).map((hook) => (
            <p key={hook.command} role="status" className="flex items-center gap-2 text-xs text-fg-muted">
              {hook.state === "running" ? <Spinner className="size-3" /> : null}
              <span className="min-w-0 truncate font-mono">{hook.command}</span>
              <span className={cn("shrink-0", hook.state === "failed" && "text-danger")}>{t(`ai.agent.hook.${hook.state}`)}</span>
            </p>
          ))}
          {reached ? (
            <p role="status" className="flex items-center gap-2 text-xs text-fg-muted">
              {reached.state === "running" ? <Spinner className="size-3" /> : <Target size={12} className="shrink-0" />}
              <span className="min-w-0 truncate font-mono" title={reached.command}>
                {reached.command}
              </span>
              <span className={cn("shrink-0", reached.state === "met" ? "text-success" : reached.state !== "running" && "text-danger")}>
                {t(`ai.agent.goal.states.${reached.state}`, { round: reached.round, rounds: reached.rounds })}
              </span>
            </p>
          ) : null}
          {busy && draft ? (
            <div className="flex flex-col gap-1 text-[13px] text-fg">
              {draftBlocks(draft)
                .filter((b) => b.type === "text")
                .map((b, i) => (b.type === "text" && b.text.trim() ? <Prose key={i} text={b.text} /> : null))}
              {!waiting.length && !summarizing(steps) ? <Spinner className="size-3" /> : null}
            </div>
          ) : null}
          {busy && summarizing(steps) ? (
            <p role="status" className="flex items-center gap-2 text-xs text-fg-muted">
              <Spinner className="size-3" />
              {t("ai.agent.summarizing")}
            </p>
          ) : null}
          {busy ? queued.map((words, i) => <Task key={`queued ${i}`} text={words} notes={[t("ai.agent.queued")]} />) : null}
          {planned && available.includes("edit") ? (
            <div className="flex justify-start">
              <Button size="sm" onClick={() => void startTask(t("ai.agent.carryOutTask"), "edit")}>
                {t("ai.agent.carryOut")}
              </Button>
            </div>
          ) : null}
          {busy || current === null ? null : <UsageLine session={session} steps={steps} />}
          {busy ? (
            <p className="flex items-center gap-1.5 text-[11px] text-fg-subtle">
              {summarizing(steps) ? null : <Spinner className="size-3" />}
              {t("ai.agent.running")}
              <Elapsed from={beganAt(steps)} />
              <LivePace draft={draft} />
            </p>
          ) : null}
          <div ref={end} />
        </div>
      </ScrollArea>
      <AgentTasks busy={busy} />
      <AgentChanges />
      {shown ? <BackgroundBar key={shown.id} task={shown} onGone={() => void openSession(null)} /> : composer}
      <AgentReview review={review} />
      <McpDialog />
      <TraceDialog open={tracing} onClose={() => setTracing(false)} />
    </div>
  );
}
