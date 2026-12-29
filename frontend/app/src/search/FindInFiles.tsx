import { Button, IconButton, Input, Select, Spinner, cn, toast } from "@devforge/ui";
import { ItemIcon } from "@devforge/plugin-ui";
import { CaseSensitive, ChevronDown, ChevronRight, FolderOpen, History, Regex, Search, WholeWord } from "lucide-react";
import { useEffect, useMemo, useRef, useState, type KeyboardEvent, type MouseEvent } from "react";
import { useTranslation } from "react-i18next";
import { create } from "zustand";

import { openMenu } from "../chrome/contextMenu.tsx";
import { core } from "../dfp.ts";
import { allTabs, isPictureTab } from "../editor/layout.ts";
import { activeCommands, openFile, sendTyping, useEditor } from "../editor/store.ts";
import { errorText } from "../errors.ts";
import i18n from "../i18n.ts";
import { useDecoration, useDecorations } from "../files/decorations.ts";
import { decorationClass } from "../files/decorationIndex.ts";
import { type ChangeSet, refactor } from "../refactor/store.ts";
import { SCOPES, scopeQuery, type FindScope } from "./findScope.ts";
import { rows, segments, splitPath, type FileMatches, type Row, type Summary } from "./findResults.ts";

const MAX_SHOWN = 5000;

interface FindState {
  open: boolean;
  query: string;
  caseSensitive: boolean;
  wholeWord: boolean;
  regex: boolean;
  mask: string;
  scope: FindScope;
  /** The folder searched when that is the scope. */
  folder: string;
  /** Whether what is found is to be replaced, by `replacement`. */
  replacing: boolean;
  replacement: string;
}

/** The dialog keeps what was searched last between openings. */
export const useFindInFiles = create<FindState>()(() => ({
  open: false,
  query: "",
  caseSensitive: false,
  wholeWord: false,
  regex: false,
  mask: "",
  scope: "project",
  folder: "",
  replacing: false,
  replacement: "",
}));

/** Opens find in files when the core asks (the menu or its shortcut). */
export async function connectFindInFiles(): Promise<void> {
  const client = await core();
  client?.subscribe("findInFiles/open", (params) => {
    const { replace, args } = (params ?? {}) as { replace?: boolean; args?: { item?: { path?: unknown } } | null };
    const folder = args?.item?.path;
    // A line's part that is selected is what is looked for.
    const selected = activeCommands()?.selection()?.text;
    useFindInFiles.setState({
      open: true,
      ...(replace ? { replacing: true } : {}),
      ...(typeof folder === "string" ? { scope: "folder", folder } : {}),
      ...(selected && !selected.includes("\n") && typeof folder !== "string" ? { query: selected } : {}),
    });
  });
}

/** What the core is asked to look for, or null while there is nothing to. */
function asked({ query, caseSensitive, wholeWord, regex, mask, scope, folder }: FindState) {
  if (!query) return null;
  const open = allTabs(useEditor.getState().layout).filter((tab) => !isPictureTab(tab)).map((tab) => tab.document.path);
  const place = scopeQuery(scope, { folder, open, index: useDecorations.getState().index });
  return place && { query, caseSensitive, wholeWord, regex, mask: mask || null, ...place };
}

/** Keeps what was searched for, once it was of use. */
function remember(): void {
  const { query } = useFindInFiles.getState();
  const kept = async () => (await core())?.request("search/remember", { text: query });
  kept().catch((reason: unknown) => console.warn("search/remember", reason));
}

/** Shows what replacing everything found changes, to be looked over and applied. */
async function replaceAll(): Promise<void> {
  const state = useFindInFiles.getState();
  const query = asked(state);
  const client = await core();
  if (!client || !query) return;
  try {
    await sendTyping();
    const { changeSet, limited } = await client.request<{ changeSet: ChangeSet; limited: boolean }>("search/replacement", {
      ...query,
      replacement: state.replacement,
    });
    if (changeSet.changes.length === 0) {
      toast({ title: i18n.t("findInFiles.nothingToReplace") });
      return;
    }
    if (limited) toast({ title: i18n.t("findInFiles.replaceLimited", { count: MAX_SHOWN }), tone: "warning" });
    remember();
    useFindInFiles.setState({ open: false });
    await refactor({ ...changeSet, title: "findInFiles.replaceTitle", titleParams: { text: state.query } }, null, true, "change");
  } catch (reason) {
    toast({ title: errorText(reason), tone: "danger" });
  }
}

function openRow(row: Row | undefined): void {
  if (!row) return;
  const reveal =
    row.kind === "line"
      ? { line: row.match.line, from: row.match.ranges[0]?.[0] ?? 0, to: row.match.ranges[0]?.[1] ?? 0 }
      : undefined;
  remember();
  useFindInFiles.setState({ open: false });
  openFile(row.file.path, reveal ? { reveal } : {}).catch((reason: unknown) => toast({ title: errorText(reason), tone: "danger" }));
}

/** Find in files: a text or pattern over the project's files, matches listed by file. */
export function FindInFiles() {
  const { t } = useTranslation();
  const state = useFindInFiles();
  const { open, query, caseSensitive, wholeWord, regex, mask, scope, folder, replacing, replacement } = state;
  const [preparing, setPreparing] = useState(false);
  const [files, setFiles] = useState<FileMatches[]>([]);
  const [summary, setSummary] = useState<Summary | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [active, setActive] = useState(1);
  const input = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLUListElement>(null);
  const shown = useMemo(() => rows(files), [files]);

  useEffect(() => {
    if (open) requestAnimationFrame(() => input.current?.select());
  }, [open]);

  // Every change searches again; the search before it is cancelled.
  useEffect(() => {
    if (!open) return;
    const abort = new AbortController();
    setFiles([]);
    setSummary(null);
    setFailure(null);
    setActive(1);
    const wanted = asked(useFindInFiles.getState());
    if (!wanted) {
      setLoading(false);
      return;
    }
    const timer = setTimeout(async () => {
      const client = await core();
      if (!client) return;
      setLoading(true);
      try {
        const done = await client.request<Summary | null>(
          "search/findInFiles",
          wanted,
          {
            signal: abort.signal,
            onChunk: (chunk) => {
              const found = (chunk as { files?: FileMatches[] } | null)?.files;
              if (!abort.signal.aborted && found?.length) setFiles((before) => [...before, ...found]);
            },
          },
        );
        if (!abort.signal.aborted) setSummary(done);
      } catch (reason) {
        if (!abort.signal.aborted) setFailure(errorText(reason));
      } finally {
        if (!abort.signal.aborted) setLoading(false);
      }
    }, 150);
    return () => {
      clearTimeout(timer);
      abort.abort();
    };
  }, [open, query, caseSensitive, wholeWord, regex, mask, scope, folder]);

  useEffect(() => {
    list.current?.querySelector(`[data-index="${active}"]`)?.scrollIntoView({ block: "nearest" });
  }, [active]);

  if (!open) return null;
  const close = () => useFindInFiles.setState({ open: false });
  const set = (change: Partial<FindState>) => useFindInFiles.setState(change);
  // Arrows move over matched lines; file rows are headings.
  const step = (from: number, by: number) => {
    for (let i = from + by; i >= 0 && i < shown.length; i += by) if (shown[i]?.kind === "line") return i;
    return from;
  };
  const prepare = () => {
    if (preparing) return;
    setPreparing(true);
    void replaceAll().finally(() => setPreparing(false));
  };
  const showHistory = async (event: MouseEvent<HTMLElement>) => {
    const box = event.currentTarget.getBoundingClientRect();
    const client = await core();
    const texts = (await client?.request<string[]>("search/history", null).catch(() => [])) ?? [];
    openMenu(
      { x: box.left, y: box.bottom + 2 },
      texts.length > 0
        ? texts.map((text) => ({ kind: "item", id: text, label: text.length > 80 ? `${text.slice(0, 80)}…` : text, onSelect: () => set({ query: text }) }))
        : [{ kind: "item", id: "none", label: t("findInFiles.noHistory"), disabled: true, onSelect: () => {} }],
    );
  };
  const pickFolder = async () => {
    try {
      const client = await core();
      const picked = await client?.request<{ path: string | null }>("shell/pickFolder", null);
      if (picked?.path) set({ folder: picked.path });
    } catch (reason) {
      toast({ title: errorText(reason), tone: "danger" });
    }
  };
  const keys = (event: KeyboardEvent<HTMLElement>) => {
    const { target } = event;
    // A list that is open takes its own keys.
    if (!(target instanceof HTMLElement) || target.getAttribute("aria-expanded") === "true" || event.nativeEvent.isComposing) return;
    if (event.key === "Escape") close();
    else if (event.key === "ArrowDown" && target === input.current) setActive((i) => step(i, 1));
    else if (event.key === "ArrowUp" && target === input.current) setActive((i) => step(i, -1));
    else if (event.key === "Enter" && target === input.current) openRow(shown[active]);
    else return;
    event.preventDefault();
  };
  const matches = summary?.matches ?? shown.reduce((sum, row) => sum + (row.kind === "line" ? row.match.ranges.length : 0), 0);

  let status: string;
  if (failure) status = failure;
  else if (!query) status = t("findInFiles.typeToSearch");
  else if (scope === "folder" && !folder.trim()) status = t("findInFiles.chooseFolder");
  else if (summary && summary.files === 0) status = t("findInFiles.nothing");
  else if (loading && !summary) status = t("findInFiles.searching");
  else status = t("findInFiles.summary", { matches, files: summary?.files ?? files.length });

  return (
    <div className="fixed inset-0 z-modal flex justify-center bg-overlay pt-[10vh]" onPointerDown={(event) => event.target === event.currentTarget && close()}>
      <div
        role="dialog"
        aria-label={t(replacing ? "findInFiles.replaceIn" : "findInFiles.title")}
        className="flex h-[70vh] w-[760px] animate-pop-in flex-col overflow-hidden rounded-popover bg-elevated shadow-modal"
        onKeyDown={keys}
      >
        <div className="flex items-center justify-between border-b border-border px-3 py-2">
          <span className="text-[13px] font-medium text-fg">{t(replacing ? "findInFiles.replaceIn" : "findInFiles.title")}</span>
          <span className="text-[11px] text-fg-subtle">{t("findInFiles.hint")}</span>
        </div>
        <div className="flex items-center gap-1 px-3">
          <IconButton
            size="sm"
            label={t(replacing ? "findInFiles.hideReplace" : "findInFiles.showReplace")}
            icon={replacing ? <ChevronDown size={14} /> : <ChevronRight size={14} />}
            aria-expanded={replacing}
            onClick={() => set({ replacing: !replacing })}
          />
          <Search size={15} className="shrink-0 text-fg-muted" />
          <input
            ref={input}
            aria-label={t("findInFiles.placeholder")}
            placeholder={t("findInFiles.placeholder")}
            value={query}
            spellCheck={false}
            onChange={(event) => set({ query: event.target.value })}
            className="h-10 min-w-0 flex-1 bg-transparent px-1 font-mono text-[13px] text-fg outline-none placeholder:font-sans placeholder:text-fg-subtle"
          />
          {loading && <Spinner className="mr-1 size-3.5" />}
          <IconButton size="sm" label={t("findInFiles.caseSensitive")} icon={<CaseSensitive size={15} />} active={caseSensitive} onClick={() => set({ caseSensitive: !caseSensitive })} />
          <IconButton size="sm" label={t("findInFiles.wholeWord")} icon={<WholeWord size={15} />} active={wholeWord} onClick={() => set({ wholeWord: !wholeWord })} />
          <IconButton size="sm" label={t("findInFiles.regex")} icon={<Regex size={15} />} active={regex} onClick={() => set({ regex: !regex })} />
          <IconButton size="sm" label={t("findInFiles.history")} icon={<History size={14} />} onClick={(event) => void showHistory(event)} />
        </div>
        {replacing && (
          <div className="flex items-center gap-2 px-3 pb-2">
            <Input
              size="sm"
              className="flex-1 font-mono"
              aria-label={t("findInFiles.replacement")}
              placeholder={t(regex ? "findInFiles.replacementRegex" : "findInFiles.replacement")}
              value={replacement}
              spellCheck={false}
              onValueChange={(value) => set({ replacement: value })}
              onKeyDown={(event) => event.key === "Enter" && !event.nativeEvent.isComposing && prepare()}
            />
            <Button size="sm" variant="primary" disabled={shown.length === 0} loading={preparing} onClick={prepare}>
              {t("findInFiles.replaceAll")}
            </Button>
          </div>
        )}
        <div className="flex items-center gap-2 px-3 pb-2">
          <Select
            size="sm"
            className="w-40 shrink-0"
            aria-label={t("findInFiles.scope")}
            value={scope}
            onValueChange={(value) => set({ scope: value as FindScope })}
            options={SCOPES.map((value) => ({ value, label: t(`findInFiles.scopes.${value}`) }))}
          />
          {scope === "folder" && (
            <>
              <Input size="sm" className="min-w-0 flex-1" aria-label={t("findInFiles.folder")} placeholder={t("findInFiles.folder")} value={folder} onValueChange={(value) => set({ folder: value })} />
              <IconButton size="sm" label={t("findInFiles.pickFolder")} icon={<FolderOpen size={14} />} onClick={() => void pickFolder()} />
            </>
          )}
          <Input
            size="sm"
            className={scope === "folder" ? "w-56 shrink-0" : "min-w-0 flex-1"}
            aria-label={t("findInFiles.mask")}
            placeholder={t("findInFiles.maskPlaceholder")}
            value={mask}
            onValueChange={(value) => set({ mask: value })}
          />
        </div>
        <ul ref={list} role="listbox" aria-label={t("findInFiles.results")} className="min-h-0 flex-1 overflow-auto border-t border-border p-1">
          {shown.map((row, index) =>
            row.kind === "file" ? (
              <FileRow key={`f-${row.file.path}`} file={row.file} />
            ) : (
              <li
                key={`l-${row.file.path}-${row.match.line}`}
                role="option"
                data-index={index}
                aria-selected={index === active}
                onPointerMove={() => setActive(index)}
                onClick={() => openRow(row)}
                className={cn("flex h-6 cursor-default items-center gap-3 rounded-control pr-2 pl-7 text-[12px]", index === active && "bg-primary-soft")}
              >
                <span className="w-10 shrink-0 text-right font-mono text-fg-subtle tabular-nums">{row.match.line + 1}</span>
                <span className="min-w-0 flex-1 truncate font-mono whitespace-pre text-fg">
                  {segments(row.match).map((part, i) =>
                    part.marked ? (
                      <mark key={i} className="rounded-sm bg-warning-soft text-fg">
                        {part.text}
                      </mark>
                    ) : (
                      <span key={i}>{part.text}</span>
                    ),
                  )}
                </span>
              </li>
            ),
          )}
        </ul>
        <div className={cn("flex h-7 shrink-0 items-center gap-2 border-t border-border px-3 text-[12px]", failure ? "text-danger" : "text-fg-muted")}>
          <span className="truncate">{status}</span>
          {summary?.limited && <span className="ml-auto shrink-0 text-warning">{t("findInFiles.limited", { count: MAX_SHOWN })}</span>}
        </div>
      </div>
    </div>
  );
}

function FileRow({ file }: { file: FileMatches }) {
  const { name, folder } = splitPath(file.relative);
  const mark = useDecoration(file.path);
  return (
    <li role="presentation" className="flex h-6 items-center gap-2 px-2 pt-1 text-[12px]">
      <ItemIcon name="file-text" file={name} />
      <span className={cn("truncate font-medium", decorationClass(mark) || "text-fg")}>{name}</span>
      <span className="min-w-0 flex-1 truncate text-fg-subtle">{folder}</span>
      <span className="shrink-0 text-fg-subtle tabular-nums">{file.lines.length}</span>
    </li>
  );
}
