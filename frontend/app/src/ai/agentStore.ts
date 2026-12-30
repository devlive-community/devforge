// The agent of the window: its sessions (`aiAgent/*`), the run going on (`aiAgent/delta`,
// `aiAgent/step`, `aiAgent/done`), the calls waiting for the user, and the review of what a
// session changed.

import type { DfpError } from "@devforge/protocol";
import { toast } from "@devforge/ui";
import i18next from "i18next";
import { create } from "zustand";

import { core } from "../dfp.ts";
import { loadNamespaces } from "../i18n.ts";
import { endedAs, type NoticeKind } from "./agentModel.ts";
import { tell } from "./notice.ts";
import { fileNameOf, markdownOf } from "./agentExport.ts";
import type { AiRoute } from "../settings/schema.ts";
import type { Routes, Usage } from "./agentRoutes.ts";
import { errorText } from "../errors.ts";
import { problemText } from "../plugins/problems.ts";
import { EMPTY_DRAFT, apply, type Block, type Delta, type Draft } from "./model.ts";
import { openSettings, useSettings } from "../settings/store.ts";
import { openToolWindow } from "../workbench/openToolWindow.ts";
import {
  modeAmong,
  type Answer,
  type Mode,
  type ModeInfo,
  type Step,
  type SlashEntry,
} from "./agentModel.ts";
import type { Picture } from "./images.ts";
import { itemsOf, type AttachedText } from "./texts.ts";
import { needsOwnCopy, titleOf } from "./backgroundModel.ts";
import { loadBackground, startApart, useBackground } from "./backgroundStore.ts";
import { contextOf } from "./context.ts";
import { call, mentionKinds, workspace } from "./store.ts";

export type { Mode, ModeInfo };

export interface Session {
  id: number;
  title: string;
  workspace: string;
  mode: Mode;
  finish: string | null;
  updated: number;
  running: boolean;
  /** The model chosen for it; none follows the settings. */
  route?: AiRoute;
  usage: { last: Usage; total: Usage };
}

export interface AgentMessage {
  role: "user" | "assistant";
  content: Block[];
}

export interface Checkpoint {
  id: number;
  call: string;
  tool: string;
  files: string[];
  at: number;
  rolledBack: boolean;
}

export interface FileReview {
  path: string;
  from?: string;
  status: "added" | "deleted" | "moved" | "modified";
  before: string | null;
  after: string | null;
}

interface AgentStore {
  sessions: Session[];
  current: number | null;
  messages: AgentMessage[];
  /** How many of them were taken over from another session. */
  taken: number;
  steps: Step[];
  /** The task of the run going on, until the session holds it. */
  task: string | null;
  draft: Draft | null;
  /** What the user added to the run and the model has not been sent yet. */
  queued: string[];
  /** What a session's run ended without taking along, for its composer. */
  unsaid: Record<number, string>;
  running: number[];
  /** The sessions with a call that waits for the user. */
  waiting: number[];
  modes: ModeInfo[];
  mode: Mode;
  /** Why the plugin that would decide the auto mode cannot work. */
  autoProblem: string | null;
  /** The models there are, once they are known. */
  routes: Routes | null;
  /** The model chosen for the next task; none follows the settings. */
  route: AiRoute | null;
  loaded: boolean;
  /** The review of the session shown, while it is open. */
  review: { files: FileReview[]; checkpoints: Checkpoint[] } | null;
}

export const useAgent = create<AgentStore>()(() => ({
  sessions: [],
  current: null,
  messages: [],
  taken: 0,
  steps: [],
  task: null,
  draft: null,
  queued: [],
  unsaid: {},
  running: [],
  waiting: [],
  modes: [],
  mode: "edit",
  autoProblem: null,
  routes: null,
  route: null,
  loaded: false,
  review: null,
}));

async function attempt<T>(method: string, params: unknown = null): Promise<T | undefined> {
  try {
    return await call<T>(method, params);
  } catch (reason) {
    toast({ title: errorText(reason), tone: "danger" });
    return undefined;
  }
}

const FINISH_NOTES: Record<string, string> = {
  budget: "ai.agent.finish.budget",
  refused: "ai.agent.finish.refused",
  truncated: "ai.agent.finish.truncated",
};

/** What the runs of this window were asked, by session: it is stored only as they go on. */
const askedOf = new Map<number, string>();

function taskOf(id: number): string | null {
  const { sessions } = useAgent.getState();
  const apart = useBackground.getState().tasks.find((one) => one.session === id);
  return askedOf.get(id) ?? apart?.text ?? sessions.find((session) => session.id === id)?.title ?? null;
}

/** The sessions that were shown: how the parts another task had carried out ended is no news. */
const seen = new Set<number>();

/** Tells of a session of this window's project; every window hears of all. */
function tellOf(kind: NoticeKind, id: number): void {
  const { current, running, sessions } = useAgent.getState();
  if (!running.includes(id)) return;
  const task = useBackground.getState().tasks.find((one) => one.session === id);
  const title = sessions.find((session) => session.id === id)?.title ?? (task && titleOf(task));
  void tell(kind, title);
  if (id === current || (kind !== "waiting" && !seen.has(id)) || useSettings.getState().values["ai.notify"] === false) return;
  toast({
    title: i18next.t(`ai.agent.notice.${kind}`),
    ...(title ? { description: title } : {}),
    tone: kind === "done" ? "success" : "warning",
    action: {
      label: i18next.t("ai.agent.notice.open"),
      onClick: () => {
        openToolWindow((window) => window.builtin === "aiAgent");
        void openSession(id);
      },
      lasting: true,
    },
  });
}

/** Asks anew which sessions have a call that waits for the user. */
async function refreshWaiting(): Promise<void> {
  const waiting = await call<number[]>("aiAgent/waiting").catch(() => null);
  if (waiting) useAgent.setState({ waiting });
}

let subscribed = false;
/** Sessions whose run ended since it was last started: that may be told before the start is answered. */
const over = new Set<number>();

/** Loads the sessions and modes and follows runs; once. */
export async function loadAgent(): Promise<void> {
  const client = await core();
  if (!client) return;
  if (!subscribed) {
    subscribed = true;
    client.subscribe("aiAgent/delta", (params) => {
      const { session, delta } = params as { session: number; delta: Delta };
      useAgent.setState((state) =>
        state.current === session
          ? { draft: delta.type === "start" ? apply(EMPTY_DRAFT, delta) : apply(state.draft ?? EMPTY_DRAFT, delta) }
          : {},
      );
    });
    client.subscribe("aiAgent/step", (params) => {
      const { session, step } = params as { session: number; step: Step };
      if (step.kind === "call" && step.decision === "ask") {
        tellOf("waiting", session);
        void refreshWaiting();
      }
      useAgent.setState((state) => {
        if (state.current !== session) return {};
        const taken = step.kind === "said" ? state.queued.indexOf(step.text) : -1;
        return { steps: [...state.steps, step], queued: state.queued.filter((_, i) => i !== taken) };
      });
    });
    client.subscribe("settings/changed", (params) => {
      void refreshModes();
      // Asking providers for their models may reach a service: only when it could matter.
      const keys = ((params as { keys?: unknown } | null)?.keys ?? []) as string[];
      if (keys.some((key) => key.startsWith("ai"))) void refreshRoutes();
    });
    client.subscribe("plugins/changed", () => void refreshModes());
    client.subscribe("aiAgent/done", (params) => {
      const { session, finish, error, unsaid } = params as { session: number; finish: string; error: unknown; unsaid?: string[] };
      over.add(session);
      const ended = endedAs(finish, error);
      // Said in the moment it finished: that is the next task. After anything else the user decides.
      const next = finish === "done" && useAgent.getState().current === session ? unsaid?.join("\n") : undefined;
      if (ended) tellOf(ended, session);
      useAgent.setState((state) => ({
        running: state.running.filter((id) => id !== session),
        queued: state.current === session ? [] : state.queued,
        unsaid: unsaid?.length && !next ? { ...state.unsaid, [session]: unsaid.join("\n") } : state.unsaid,
      }));
      if (error) toast({ title: errorText(error), tone: "danger" });
      else if (FINISH_NOTES[finish]) toast({ title: i18next.t(FINISH_NOTES[finish] as never), tone: "warning" });
      const shown = useAgent.getState().current === session ? openSession(session) : Promise.resolve();
      if (next) {
        void shown.then(async () => {
          const here = useAgent.getState().current === session;
          if (!here || !(await startTask(next))) useAgent.setState((state) => ({ unsaid: { ...state.unsaid, [session]: next } }));
        });
      }
      void refreshSessions();
    });
  }
  // Not waited for: a service that does not answer would hold up the window.
  void refreshRoutes();
  await Promise.all([refreshModes(), loadBackground(() => void refreshSessions())]);
  await refreshSessions();
  useAgent.setState({ loaded: true });
}

const AUTO_POINT = "org.devlive.devforge.platform.aiApprovalPolicy";

/** A mode chosen before the settings allowed it: taken once they do. */
let wanted: Mode | null = null;

/** What keeps the plugin that decides the auto mode from working, if there is one. */
async function problemOfAuto(): Promise<string | null> {
  type Listed = { id: string; label: string; problem: DfpError | null; offers: string[] };
  const plugins = await call<Listed[]>("plugins/list", { query: "" }).catch(() => []);
  const problem = plugins.find((plugin) => plugin.problem && plugin.offers.includes(AUTO_POINT))?.problem;
  return problem ? problemText(problem, plugins) : null;
}

async function refreshModes(): Promise<void> {
  const modes = (await attempt<ModeInfo[]>("aiAgent/modes", { workspace: workspace() })) ?? [];
  const autoProblem = modes.some((m) => m.mode === "auto" && !m.policy) ? await problemOfAuto() : null;
  useAgent.setState((state) => {
    const mode = modeAmong(modes, wanted, state.mode);
    if (mode === wanted) wanted = null;
    return { modes, mode, autoProblem };
  });
}

async function refreshRoutes(): Promise<void> {
  // Without them the settings' own model is used, and a start says what is wrong.
  const routes = await call<Routes>("aiAgent/routes", { workspace: workspace() }).catch(() => null);
  const client = await core();
  if (routes && client) await loadNamespaces(client, [...new Set(routes.providers.map((provider) => provider.plugin))]);
  useAgent.setState({ routes });
}

/** How large a conversation may grow. */
export interface Room {
  context: number;
  compactAt: number;
}

/** The room there is with the model of `route`, else of the settings. */
export function roomOf(route: AiRoute | null): Promise<Room | null> {
  return call<Room>("aiAgent/room", { workspace: workspace(), route }).catch(() => null);
}

export async function refreshSessions(): Promise<void> {
  void refreshWaiting();
  const sessions = await attempt<Session[]>("aiAgent/list", { workspace: workspace() });
  if (sessions) {
    const behind = useBackground.getState().tasks.flatMap((task) => (task.state === "running" && task.session ? [task.session] : []));
    useAgent.setState({ sessions, running: [...sessions.filter((s) => s.running).map((s) => s.id), ...behind] });
  }
}

function routeAfter({ sessions, route }: AgentStore, id: number): AiRoute | null {
  const listed = sessions.find((session) => session.id === id);
  return listed ? (listed.route ?? null) : route;
}

export async function openSession(id: number | null): Promise<void> {
  if (id === null) {
    useAgent.setState({ current: null, messages: [], taken: 0, steps: [], task: null, draft: null, queued: [] });
    return;
  }
  const opened = await attempt<{ messages: AgentMessage[]; steps: Step[]; running: boolean; taken: number }>("aiAgent/open", { id });
  if (!opened) return;
  seen.add(id);
  useAgent.setState((state) => ({
    current: id,
    // One just started is not listed yet: it works with what was chosen.
    route: state.current === id ? state.route : routeAfter(state, id),
    messages: opened.messages,
    taken: opened.taken,
    steps: opened.steps,
    task: opened.running ? (state.current === id && state.task ? state.task : opened.messages.length === 0 || askedOf.has(id) ? taskOf(id) : null) : null,
    draft: opened.running && state.current === id ? state.draft : null,
    queued: opened.running && state.current === id ? state.queued : [],
    running: opened.running
      ? state.running.includes(id)
        ? state.running
        : [...state.running, id]
      : state.running.filter((r) => r !== id),
  }));
}

/** Goes on in another session with the first `message` messages of the one shown, which stays. */
export async function forkSession(message: number): Promise<boolean> {
  const made = await attempt<{ session: number }>("aiAgent/fork", { session: useAgent.getState().current, message });
  if (!made) return false;
  // Listed first, so that its model is known.
  await refreshSessions();
  await openSession(made.session);
  return true;
}

/** Chooses `mode`; one the settings keep off opens the page that allows it. */
export function setMode(mode: Mode): void {
  const { modes, autoProblem } = useAgent.getState();
  if (mode === "auto" && autoProblem) {
    toast({ title: autoProblem, tone: "warning", action: { label: i18next.t("ai.acp.settings"), onClick: () => openSettings("ai#agent"), lasting: true } });
    return;
  }
  if (modes.some((m) => m.mode === mode && !m.available)) {
    wanted = mode;
    openSettings("ai#agent");
    return;
  }
  wanted = null;
  useAgent.setState({ mode });
}

/**
 * Starts `text` in the session shown (a new one when none is), in `mode`. While another session
 * changes the project, a new one works in a copy of its own.
 */
export async function startTask(
  text: string,
  mode: Mode = useAgent.getState().mode,
  images: Picture[] = [],
  /** The message it takes the place of, with all that came after it. */
  instead?: { message: number; undo: boolean },
  texts: AttachedText[] = [],
  /** The command that has to succeed before the task is done. */
  goal = "",
): Promise<boolean> {
  const root = workspace();
  if (!root) {
    toast({ title: i18next.t("errors.ai.workspace-required"), tone: "danger" });
    return false;
  }
  const { current } = useAgent.getState();
  const context = contextOf(text, await mentionKinds());
  if (!context) return false;
  context.items.push(...itemsOf(texts));
  const options = { mode, images, route: useAgent.getState().route, ...context };
  if (current === null && useBackground.getState().available) {
    const { running, sessions } = useAgent.getState();
    const apart = needsOwnCopy(mode, running, sessions, useBackground.getState().tasks);
    if (apart && goal) {
      // A plugin starts those, which must not have commands run that nobody approved.
      toast({ title: i18next.t("ai.agent.goal.notApart"), tone: "warning" });
      return false;
    }
    const task = apart ? await startApart(text, options) : null;
    if (task) {
      await refreshSessions();
      if (task.session) await openSession(task.session);
      return true;
    }
  }
  if (current !== null) over.delete(current);
  const started = await attempt<{ session: number; mode: Mode }>("aiAgent/start", {
    session: current,
    workspace: root,
    text,
    ...options,
    ...(goal ? { goal } : {}),
    ...(instead ? { instead } : {}),
  });
  if (!started) return false;
  askedOf.set(started.session, text);
  if (current !== started.session || instead) await openSession(started.session);
  void refreshSessions();
  // Shown as it ended already.
  if (over.has(started.session)) return true;
  useAgent.setState((state) => ({
    task: text,
    draft: EMPTY_DRAFT,
    running: state.running.includes(started.session) ? state.running : [...state.running, started.session],
  }));
  return true;
}

/** The sessions of the project in which `query` is said, and where. */
export async function searchSessions(query: string): Promise<{ session: number; text: string }[]> {
  return (await attempt<{ session: number; text: string }[]>("aiAgent/search", { workspace: workspace(), query })) ?? [];
}

/** Saves the session shown as Markdown where the user says. */
export async function exportSession(): Promise<void> {
  const { current, sessions, messages } = useAgent.getState();
  const title = sessions.find((session) => session.id === current)?.title ?? i18next.t("ai.agent.newSession");
  const text = markdownOf(title, messages, {
    user: i18next.t("ai.agent.export.user"),
    agent: i18next.t("ai.agent.export.agent"),
    tool: i18next.t("ai.agent.export.tool"),
  });
  const saved = await attempt<{ path: string | null }>("shell/saveText", { name: fileNameOf(title), text });
  if (saved?.path) toast({ title: i18next.t("ai.agent.export.saved", { path: saved.path }), tone: "success" });
}

/** The commands and skills of the project; none when they cannot be read. */
export async function slashEntries(): Promise<SlashEntry[]> {
  const root = workspace();
  if (!root) return [];
  return (await attempt<SlashEntry[]>("aiAgent/commands", { workspace: root })) ?? [];
}

/** The prompts of the project's MCP servers, which are connected for it. */
export async function promptEntries(): Promise<SlashEntry[]> {
  const root = workspace();
  if (!root) return [];
  const found = await call<Omit<SlashEntry, "kind">[]>("aiMcp/prompts", { workspace: root }).catch(() => []);
  return found.map((prompt) => ({ ...prompt, kind: "prompt" }));
}

/** The project's folder with the agent's commands and skills. */
export async function agentFolder(): Promise<string> {
  const look = await attempt<{ folder: string | null }>("aiAgent/folder", { workspace: workspace() });
  return look?.folder ?? ".devforge";
}

/** Adds `text` to the run of the session shown; it goes along with the next request. */
export async function sayMore(text: string, images: Picture[] = [], texts: AttachedText[] = []): Promise<boolean> {
  const { current } = useAgent.getState();
  if (current === null) return false;
  const context = contextOf(text, await mentionKinds());
  if (!context) return false;
  context.items.push(...itemsOf(texts));
  const words = text.trim();
  useAgent.setState((state) => ({ queued: [...state.queued, words] }));
  try {
    await call("aiAgent/say", { session: current, workspace: workspace(), text: words, images, ...context });
    return true;
  } catch (error) {
    useAgent.setState((state) => ({ queued: state.queued.filter((_, i) => i !== state.queued.lastIndexOf(words)) }));
    // It ended meanwhile, so this is the next task.
    if ((error as DfpError).code === "ai.agent-not-running" && useAgent.getState().current === current) return startTask(text, undefined, images, undefined, texts);
    toast({ title: errorText(error), tone: "danger" });
    return false;
  }
}

/** What the run of session `id` left unsaid, once. */
export function takeUnsaid(id: number): string | undefined {
  const { [id]: text, ...others } = useAgent.getState().unsaid;
  if (text !== undefined) useAgent.setState({ unsaid: others });
  return text;
}

export async function answer(callId: string, given: Answer, remember = false): Promise<void> {
  const { current } = useAgent.getState();
  if (current === null) return;
  await attempt("aiAgent/approve", { session: current, call: callId, ...given, remember });
  await refreshWaiting();
}

export async function cancelRun(): Promise<void> {
  const { current } = useAgent.getState();
  if (current !== null) await attempt("aiAgent/cancel", { id: current });
}

export async function deleteSession(id: number): Promise<void> {
  if ((await attempt("aiAgent/delete", { id })) === undefined) return;
  if (useAgent.getState().current === id) await openSession(null);
  await refreshSessions();
}

/** Fetches the review of the session shown and opens it. */
export async function openReview(): Promise<void> {
  const { current } = useAgent.getState();
  if (current === null) return;
  const [files, checkpoints] = await Promise.all([
    attempt<FileReview[]>("aiAgent/review", { id: current }),
    attempt<Checkpoint[]>("aiAgent/checkpoints", { id: current }),
  ]);
  if (files && checkpoints) useAgent.setState({ review: { files, checkpoints } });
}

export function closeReview(): void {
  useAgent.setState({ review: null });
}

/** Takes back checkpoint `to` and every later one, or only what one sub-agent changed. Returns whether it did. */
export async function rollback(what: { to: number } | { call: string; index: number }): Promise<boolean> {
  const { current } = useAgent.getState();
  if (current === null) return false;
  const done = await attempt<{ checkpoints: number[]; files: number }>("to" in what ? "aiAgent/rollback" : "aiAgent/rollbackSub", { session: current, ...what });
  if (!done) return false;
  toast({ title: i18next.t("ai.agent.rolledBack", { count: done.checkpoints.length }), tone: "success" });
  await Promise.all([openReview(), openSession(current)]);
  return true;
}
