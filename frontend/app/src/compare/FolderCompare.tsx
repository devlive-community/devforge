// The files that differ between two folders: a double click compares one, and files can be
// copied to the other side.

import { Button, Checkbox, ConfirmDialog, Empty, IconButton, Input, Modal, Select, Spinner, cn, toast } from "@devforge/ui";
import { ArrowLeft, ArrowRight, FileDiff, RefreshCw } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState, type KeyboardEvent, type MouseEvent } from "react";
import { useTranslation } from "react-i18next";

import { Elapsed } from "../ai/Elapsed.tsx";
import { call } from "../ai/host.ts";
import { showDiff, type DiffPicture } from "../diff/store.ts";
import { core } from "../dfp.ts";
import { errorText } from "../errors.ts";
import { isPicture } from "../preview/kinds.ts";
import { sizeText } from "../sizes.ts";
import { closeFolders, copyOf, fileIn, kindOf, shownEntries, useFolders, type FolderEntry, type FolderResult, type Kind, type Side } from "./folders.ts";

const ROW = 28;

export function FolderCompare() {
  const { t } = useTranslation();
  const { left, right } = useFolders();
  return (
    <Modal open={left !== null} onOpenChange={(next) => !next && closeFolders()} title={t("folders.title")} closeLabel={t("common.close")} size="xl" dismissible={false}>
      {left !== null && <Folders key={`${left}\n${right}`} left={left} right={right} />}
    </Modal>
  );
}

function Folders({ left, right }: { left: string; right: string }) {
  const { t } = useTranslation();
  const [all, setAll] = useState(false);
  const [round, setRound] = useState(0);
  const [found, setFound] = useState<FolderResult | null>(null);
  const [error, setError] = useState<string | null>(null);
  /** When the comparison that runs began. */
  const [since, setSince] = useState<number | undefined>(() => Date.now());
  const [kind, setKind] = useState<Kind | "any">("any");
  const [query, setQuery] = useState("");
  const [chosen, setChosen] = useState<ReadonlySet<string>>(new Set());
  const [cursor, setCursor] = useState(0);
  const [copy, setCopy] = useState<{ to: Side; paths: string[]; replaced: number } | null>(null);
  const [copying, setCopying] = useState(false);

  useEffect(() => {
    const abort = new AbortController();
    setSince(Date.now());
    const compare = async () => {
      const client = await core();
      const answer = await client?.request<FolderResult>("folders/compare", { left, right, all }, { signal: abort.signal });
      if (abort.signal.aborted || !answer) return;
      setFound(answer);
      setError(null);
      setChosen(new Set());
      setCursor(0);
      setSince(undefined);
    };
    compare().catch((reason: unknown) => {
      if (abort.signal.aborted) return;
      setFound(null);
      setError(errorText(reason));
      setSince(undefined);
    });
    return () => abort.abort();
  }, [left, right, all, round]);

  const entries = useMemo(() => shownEntries(found?.entries ?? [], kind, query), [found, kind, query]);
  const busy = since !== undefined;
  const picked = entries.filter((entry) => chosen.has(entry.path));

  const compare = useCallback(
    async (entry: FolderEntry) => {
      const [before, after] = [fileIn(left, entry.path), fileIn(right, entry.path)];
      try {
        if (isPicture(entry.path)) {
          const picture = (side: Side) => (entry[side] === undefined ? null : call<DiffPicture>("folders/picture", { path: entry.path, side }));
          const [one, other] = await Promise.all([picture("left"), picture("right")]);
          return showDiff({ title: entry.path, left: { title: before, picture: one }, right: { title: after, picture: other } });
        }
        const text = async (side: Side, path: string) => (entry[side] === undefined ? "" : (await call<{ text: string }>("document/text", { path })).text);
        const [one, other] = await Promise.all([text("left", before), text("right", after)]);
        showDiff({ title: entry.path, left: { title: before, text: one }, right: { title: after, text: other } });
      } catch (reason) {
        toast({ title: errorText(reason), tone: "danger" });
      }
    },
    [left, right],
  );

  const doCopy = async () => {
    if (!copy) return;
    setCopying(true);
    try {
      await call("folders/copy", { paths: copy.paths, to: copy.to });
      toast({ title: t("folders.copied", { count: copy.paths.length }), tone: "success" });
    } catch (reason) {
      toast({ title: errorText(reason), tone: "danger" });
    }
    // Some may have been copied before one failed.
    setCopying(false);
    setCopy(null);
    setRound((old) => old + 1);
  };

  const choose = (index: number, event: MouseEvent | KeyboardEvent) => {
    const entry = entries[index];
    if (!entry) return;
    if (event.shiftKey) {
      setChosen(new Set(entries.slice(Math.min(cursor, index), Math.max(cursor, index) + 1).map((one) => one.path)));
      return;
    }
    const next = new Set(event.metaKey || event.ctrlKey ? chosen : []);
    if (!next.delete(entry.path)) next.add(entry.path);
    setChosen(next);
    setCursor(index);
  };

  const kinds: (Kind | "any")[] = ["any", "changed", "left", "right"];
  const button = (to: Side) => {
    const what = copyOf(picked, to);
    return (
      <Button size="sm" disabled={busy || what.paths.length === 0} onClick={() => setCopy({ to, ...what })}>
        {to === "left" ? <ArrowLeft size={14} /> : <ArrowRight size={14} />}
        {t(to === "left" ? "folders.toLeft" : "folders.toRight")}
      </Button>
    );
  };

  return (
    <div className="flex h-[min(640px,calc(100vh-120px))] flex-col">
      <div className="grid shrink-0 grid-cols-2 border-b border-border text-xs text-fg-muted">
        <div className="truncate px-3 py-1.5 text-left [direction:rtl]" title={left}><bdi>{left}</bdi></div>
        <div className="truncate border-l border-border px-3 py-1.5 text-left [direction:rtl]" title={right}><bdi>{right}</bdi></div>
      </div>
      <div className="flex shrink-0 flex-wrap items-center gap-2 border-b border-border px-3 py-2">
        <Input size="sm" className="w-52" aria-label={t("folders.filter")} placeholder={t("folders.filter")} value={query} onValueChange={setQuery} />
        <Select size="sm" className="w-36" aria-label={t("folders.show")} value={kind} onValueChange={setKind} options={kinds.map((value) => ({ value, label: t(`folders.${value}`) }))} />
        <span className="flex-1" />
        <Button size="sm" disabled={busy || picked.length !== 1} onClick={() => picked[0] && void compare(picked[0])}>
          <FileDiff size={14} />
          {t("folders.open")}
        </Button>
        {button("left")}
        {button("right")}
        <IconButton size="sm" label={t("folders.again")} icon={<RefreshCw size={14} />} disabled={busy} onClick={() => setRound((old) => old + 1)} />
      </div>
      <div className="relative flex min-h-0 flex-1 flex-col">
        {error ? (
          <Empty title={error} />
        ) : found && entries.length === 0 ? (
          <Empty title={t(found.entries.length === 0 ? "folders.same" : "folders.noMatch")} />
        ) : (
          <List entries={entries} chosen={chosen} cursor={cursor} onCursor={setCursor} onChoose={choose} onOpen={(entry) => void compare(entry)} />
        )}
        {busy && (
          <div className="absolute inset-0 flex items-center justify-center gap-2 bg-surface/80 text-xs text-fg-muted">
            <Spinner />
            {t("folders.busy")}
            <Elapsed from={since} />
          </div>
        )}
      </div>
      <div className="flex h-8 shrink-0 items-center gap-3 border-t border-border px-3 text-xs text-fg-subtle">
        {found && t("folders.summary", { differing: found.entries.length, compared: found.compared })}
        {found?.truncated && <span className="text-warning">{t("folders.more", { count: found.entries.length })}</span>}
        <span className="flex-1" />
        <Checkbox className="items-center text-xs" checked={all} onCheckedChange={setAll} label={t("folders.all")} />
      </div>
      <ConfirmDialog
        open={copy !== null}
        onOpenChange={(next) => !next && setCopy(null)}
        title={t("folders.copyTitle", { count: copy?.paths.length ?? 0 })}
        message={t("folders.copyText", { folder: copy?.to === "left" ? left : right, replaced: copy?.replaced ?? 0 })}
        confirmLabel={t("folders.copy")}
        cancelLabel={t("common.cancel")}
        closeLabel={t("common.close")}
        danger={Boolean(copy?.replaced)}
        busy={copying}
        onConfirm={() => void doCopy()}
      />
    </div>
  );
}

interface ListProps {
  entries: FolderEntry[];
  chosen: ReadonlySet<string>;
  cursor: number;
  onCursor: (index: number) => void;
  onChoose: (index: number, event: MouseEvent | KeyboardEvent) => void;
  onOpen: (entry: FolderEntry) => void;
}

/** Only the rows in sight are drawn: there can be thousands. */
function List({ entries, chosen, cursor, onCursor, onChoose, onOpen }: ListProps) {
  const { t } = useTranslation();
  const box = useRef<HTMLDivElement>(null);
  const [top, setTop] = useState(0);
  const [height, setHeight] = useState(480);
  useEffect(() => {
    const element = box.current;
    if (!element) return;
    const watch = new ResizeObserver(() => setHeight(element.clientHeight));
    watch.observe(element);
    return () => watch.disconnect();
  }, []);
  const first = Math.max(0, Math.floor(top / ROW) - 5);
  const seen = entries.slice(first, first + Math.ceil(height / ROW) + 10);

  const keys = (event: KeyboardEvent) => {
    const page = Math.max(1, Math.floor(height / ROW) - 1);
    const by = { ArrowDown: 1, ArrowUp: -1, PageDown: page, PageUp: -page, Home: -entries.length, End: entries.length }[event.key];
    if (by !== undefined) {
      event.preventDefault();
      const next = Math.min(Math.max(cursor + by, 0), entries.length - 1);
      onCursor(next);
      const element = box.current;
      if (element && next * ROW < element.scrollTop) element.scrollTop = next * ROW;
      else if (element && (next + 1) * ROW > element.scrollTop + element.clientHeight) element.scrollTop = (next + 1) * ROW - element.clientHeight;
    } else if (event.key === " ") {
      event.preventDefault();
      onChoose(cursor, event);
    } else if (event.key === "Enter") {
      event.preventDefault();
      const entry = entries[cursor];
      if (entry) onOpen(entry);
    }
  };

  const size = (bytes: number | undefined) => <span className="w-20 shrink-0 text-right text-fg-subtle tabular-nums">{bytes === undefined ? "—" : sizeText(bytes)}</span>;
  return (
    <div
      ref={box}
      role="listbox"
      aria-label={t("folders.files")}
      aria-multiselectable
      aria-activedescendant={entries[cursor] ? `folder-entry-${cursor}` : undefined}
      tabIndex={0}
      onKeyDown={keys}
      onScroll={(event) => setTop(event.currentTarget.scrollTop)}
      className="min-h-0 flex-1 overflow-auto text-xs outline-none focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-ring"
    >
      <div className="relative" style={{ height: entries.length * ROW }}>
        {seen.map((entry, at) => {
          const index = first + at;
          const kind = kindOf(entry);
          return (
            <div
              key={entry.path}
              id={`folder-entry-${index}`}
              role="option"
              aria-selected={chosen.has(entry.path)}
              onClick={(event) => onChoose(index, event)}
              onDoubleClick={() => onOpen(entry)}
              style={{ top: index * ROW, height: ROW }}
              className={cn("absolute inset-x-0 flex cursor-default items-center gap-3 px-3 select-none hover:bg-hover", chosen.has(entry.path) && "bg-primary-soft hover:bg-primary-soft", index === cursor && "outline outline-1 -outline-offset-1 outline-border")}
            >
              <span className="min-w-0 flex-1 truncate text-fg" title={entry.path}>{entry.path}</span>
              <span className={cn("w-32 shrink-0 truncate", { changed: "text-info", left: "text-danger", right: "text-success" }[kind])}>{t(`folders.${kind}`)}</span>
              {size(entry.left)}
              {size(entry.right)}
            </div>
          );
        })}
      </div>
    </div>
  );
}
