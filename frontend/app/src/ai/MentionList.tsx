// What could stand where a mention is typed, above a composer: the kinds of mention, and the
// project's files, folders and symbols. The text keeps the focus and the keys.

import { cn } from "@devforge/ui";
import { type KeyboardEvent, type ReactNode, type RefObject, useEffect, useLayoutEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";

import { allTabs } from "../editor/layout.ts";
import { useEditor } from "../editor/store.ts";
import { PLATFORM, pluginText } from "../i18n.ts";
import type { MentionKind } from "./context.ts";
import { mentionOf, within } from "./fileNames.ts";
import { call, workspace } from "./host.ts";
import { chosen, isWhole, typedAt, type Candidate, type Typed } from "./mentionModel.ts";
import { mentionKinds } from "./store.ts";

interface Hit {
  title: string;
  detail: string;
}

const MOST = 20;
/** The most of each sort when no kind of mention was named. */
const EACH = 6;

const hits = (category: string, query: string, limit: number) =>
  call<Hit[] | null>("search/query", { query, category, limit }).then((found) => found ?? []);

const parted = (path: string): [string, string] => {
  const at = path.lastIndexOf("/");
  return [path.slice(at + 1), path.slice(0, Math.max(0, at))];
};

const fileNamed = (relative: string): Candidate => {
  const [label, detail] = parted(relative);
  return { kind: "file", label, detail, text: mentionOf("file", relative), open: false };
};

async function files(query: string, limit: number): Promise<Candidate[]> {
  if (query) return (await hits("file", query, limit)).map((hit) => fileNamed(hit.detail ? `${hit.detail}/${hit.title}` : hit.title));
  // Before anything is typed: the files open in editors.
  const root = workspace() ?? "";
  const open = allTabs(useEditor.getState().layout).flatMap((tab) => within(root, tab.document.path ?? "") || []);
  return [...new Set(open)].slice(0, limit).map(fileNamed);
}

async function folders(query: string, limit: number): Promise<Candidate[]> {
  const found = await call<string[]>("search/folders", { query, limit });
  return found.map((path) => {
    const [label, detail] = parted(path);
    return { kind: "folder", label, detail, text: mentionOf("folder", path), open: false };
  });
}

async function symbols(query: string, limit: number): Promise<Candidate[]> {
  const found = query ? await hits("symbol", query, limit) : [];
  return found.map((hit) => ({ kind: "symbol", label: hit.title, detail: hit.detail, text: `@symbol:${hit.title}`, open: false }));
}

/** Those of the MCP servers, which are connected for it. */
async function resources(query: string, limit: number): Promise<Candidate[]> {
  const all = await call<{ name: string; server: string; uri: string; argument: string }[]>("aiMcp/resources", { workspace: workspace() });
  const low = query.toLowerCase();
  return all
    .filter(({ name, server, uri }) => `${server} ${name} ${uri}`.toLowerCase().includes(low))
    .slice(0, limit)
    .map(({ name, server, uri, argument }) => ({ kind: "resource", label: name, detail: `${server} · ${uri}`, text: `@resource:${argument}`, open: false }));
}

async function candidates({ mention, query }: Typed, kinds: readonly MentionKind[]): Promise<Candidate[]> {
  if (mention === "file") return files(query, MOST);
  if (mention === "folder") return folders(query, MOST);
  if (mention === "symbol") return symbols(query, MOST);
  if (mention === "resource") return resources(query, MOST);
  if (mention) return [];
  const named = kinds
    .filter((kind) => kind.mention.startsWith(query.toLowerCase()))
    .map((kind): Candidate => ({
      kind: "mention",
      label: `@${kind.mention}`,
      detail: pluginText(kind.plugin ?? PLATFORM, kind.title),
      text: `@${kind.mention}${kind.argument ? ":" : ""}`,
      open: Boolean(kind.argument),
    }));
  if (!query) return named;
  const found = await Promise.all([files(query, EACH), folders(query, EACH), symbols(query, EACH)]);
  return [...named, ...found.flat()];
}

export interface Mentioning {
  /** The list, or nothing while no mention is typed. */
  list: ReactNode;
  /** Takes the keys that are the list's; whether it did. */
  onKey: (event: KeyboardEvent<HTMLTextAreaElement>) => boolean;
  /** Follows the cursor. */
  onSelect: () => void;
}

/** Candidates for the mention typed into the text area in `place`, whose text is `text`. */
export function useMentioning(place: RefObject<HTMLElement | null>, text: string, setText: (text: string) => void): Mentioning {
  const { t } = useTranslation();
  const [typed, setTyped] = useState<Typed | null>(null);
  const [found, setFound] = useState<Candidate[]>([]);
  const [active, setActive] = useState(0);
  const kinds = useRef<Promise<MentionKind[]> | null>(null);
  // Where a mention begins whose list was closed.
  const closed = useRef<number | null>(null);
  // Where the cursor goes with the text just set.
  const cursor = useRef<number | null>(null);

  const follow = () => {
    const field = place.current?.querySelector("textarea");
    const next = field && field === document.activeElement ? typedAt(field.value, field.selectionStart) : null;
    if (next?.from !== closed.current) closed.current = null;
    const shown = next && closed.current === null ? next : null;
    setTyped((now) => (now?.from === shown?.from && now?.to === shown?.to && now?.query === shown?.query && now?.mention === shown?.mention ? now : shown));
  };
  useLayoutEffect(() => {
    // With the text, not a frame later: the next key may already be there.
    const at = cursor.current;
    cursor.current = null;
    if (at !== null) {
      const field = place.current?.querySelector("textarea");
      field?.focus();
      field?.setSelectionRange(at, at);
    }
    follow();
  }, [text, place]);

  useEffect(() => {
    if (!typed) {
      setFound([]);
      return undefined;
    }
    let live = true;
    kinds.current ??= mentionKinds();
    const timer = setTimeout(() => {
      void (async () => {
        const all = await candidates(typed, (await kinds.current) ?? []).catch(() => []);
        if (!live) return;
        setFound(all);
        setActive(0);
      })();
    }, 60);
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [typed]);

  const pick = (candidate: Candidate) => {
    if (!typed) return;
    const made = chosen(text, typed, candidate);
    cursor.current = made.at;
    setText(made.text);
  };
  const at = Math.min(active, Math.max(0, found.length - 1));
  const onKey = (event: KeyboardEvent<HTMLTextAreaElement>): boolean => {
    const candidate = found[at];
    if (!typed || !candidate || event.nativeEvent.isComposing) return false;
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      setActive((at + (event.key === "ArrowDown" ? 1 : found.length - 1)) % found.length);
    } else if (event.key === "Tab" || (event.key === "Enter" && !event.shiftKey && !isWhole(text, typed, candidate))) {
      pick(candidate);
    } else if (event.key === "Escape") {
      closed.current = typed.from;
      setTyped(null);
    } else return false;
    event.preventDefault();
    return true;
  };

  const list =
    typed && found.length ? (
      <ul role="listbox" aria-label={t("ai.mentions.list")} className="max-h-48 shrink-0 overflow-auto border-t border-border py-1 text-xs">
        {found.map((candidate, i) => (
          <li
            key={`${candidate.kind} ${candidate.text} ${candidate.detail}`}
            role="option"
            aria-selected={i === at}
            ref={i === at ? (item) => item?.scrollIntoView({ block: "nearest" }) : undefined}
            onMouseDown={(event) => event.preventDefault()}
            onClick={() => pick(candidate)}
            className={cn("flex cursor-pointer items-baseline gap-2 px-2 py-1 hover:bg-hover", i === at && "bg-active")}
          >
            <span className="max-w-[60%] shrink-0 truncate font-mono text-fg">{candidate.label}</span>
            <span className="min-w-0 flex-1 truncate text-fg-muted" title={candidate.detail}>
              {candidate.detail}
            </span>
            {candidate.kind === "mention" ? null : <span className="shrink-0 text-fg-subtle">{t(`ai.mentions.${candidate.kind}`)}</span>}
          </li>
        ))}
      </ul>
    ) : null;
  return { list, onKey, onSelect: follow };
}
