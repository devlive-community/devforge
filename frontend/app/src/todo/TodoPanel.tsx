import { Empty, Input, Spinner, cn, toast } from "@devforge/ui";
import { FileText, ListTodo } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";

import { core } from "../dfp.ts";
import { openFile } from "../editor/store.ts";
import { errorText } from "../errors.ts";
import { decorationClass } from "../files/decorationIndex.ts";
import { useDecoration } from "../files/decorations.ts";
import { splitPath, type FileMatches, type Summary } from "../search/findResults.ts";
import { useSettings } from "../settings/store.ts";
import { noteFiles, pattern, type Note, type NoteFile } from "./notes.ts";

/** Changes to files within this time are read together. */
const AGAIN_MS = 500;

function go(note: Note): void {
  openFile(note.path, { reveal: { line: note.line, from: note.from, to: note.to } }).catch((reason: unknown) => toast({ title: errorText(reason), tone: "danger" }));
}

/** The notes left in the project's code (TODO, FIXME), by file. */
export function TodoPanel() {
  const { t } = useTranslation();
  const words = useSettings((state) => state.values["editor.todoWords"]);
  const query = useMemo(() => pattern(words ?? ["TODO", "FIXME"]), [words]);
  const [found, setFound] = useState<FileMatches[] | null>(null);
  const [limited, setLimited] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const [filter, setFilter] = useState("");
  const [active, setActive] = useState(0);
  const list = useRef<HTMLDivElement>(null);

  // Read again when files change; the list stays as it was until the new one is complete.
  useEffect(() => {
    if (!query) {
      setFound([]);
      setLimited(false);
      setFailure(null);
      return;
    }
    let abort = new AbortController();
    let timer: ReturnType<typeof setTimeout> | undefined;
    let unsubscribe: (() => void) | undefined;
    let gone = false;
    const read = async () => {
      timer = undefined;
      abort.abort();
      const own = new AbortController();
      abort = own;
      const client = await core();
      if (!client || own.signal.aborted) return;
      const files: FileMatches[] = [];
      try {
        const done = await client.request<Summary | null>(
          "search/findInFiles",
          { query, regex: true, caseSensitive: true, ownOnly: true },
          { signal: own.signal, onChunk: (chunk) => void files.push(...((chunk as { files?: FileMatches[] } | null)?.files ?? [])) },
        );
        if (own.signal.aborted) return;
        setFound(files);
        setLimited(done?.limited ?? false);
        setFailure(null);
      } catch (reason) {
        if (!own.signal.aborted) setFailure(errorText(reason));
      }
    };
    const follow = async () => {
      const client = await core();
      if (gone || !client) return;
      unsubscribe = client.subscribe("search/filesChanged", () => {
        timer ??= setTimeout(() => void read(), AGAIN_MS);
      });
    };
    void follow();
    void read();
    return () => {
      gone = true;
      clearTimeout(timer);
      abort.abort();
      unsubscribe?.();
    };
  }, [query]);

  const files = useMemo(() => noteFiles(found ?? [], filter), [found, filter]);
  const notes = useMemo(() => files.flatMap((file) => file.notes), [files]);
  const chosen = Math.max(0, Math.min(active, notes.length - 1));

  useEffect(() => {
    list.current?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: "nearest" });
  }, [chosen]);

  const onKeyDown = (event: React.KeyboardEvent) => {
    if (event.key === "ArrowDown") setActive(Math.min(chosen + 1, notes.length - 1));
    else if (event.key === "ArrowUp") setActive(Math.max(chosen - 1, 0));
    else if (event.key === "Enter" && !event.nativeEvent.isComposing) {
      const note = notes[chosen];
      if (note) go(note);
    } else return;
    event.preventDefault();
  };

  let status: string;
  if (failure) status = failure;
  else if (limited) status = t("todo.limited");
  else status = t("todo.summary", { notes: notes.length, files: files.length });

  let index = 0;
  return (
    <div className="flex min-h-0 flex-1 flex-col" onKeyDown={onKeyDown}>
      <div className="flex shrink-0 items-center gap-3 px-3 pb-2">
        <div className="w-64">
          <Input size="sm" aria-label={t("todo.filter")} placeholder={t("todo.filter")} value={filter} onValueChange={setFilter} />
        </div>
        {found && <span className={cn("truncate text-[12px]", failure ? "text-danger" : "text-fg-muted")}>{status}</span>}
      </div>
      {found === null && !failure ? (
        <div className="flex min-h-0 flex-1 items-center justify-center">
          <Spinner />
        </div>
      ) : notes.length === 0 ? (
        <div className="flex min-h-0 flex-1 items-center justify-center">
          <Empty icon={<ListTodo size={24} strokeWidth={1.5} />} title={failure ?? t(filter ? "todo.noMatch" : "todo.nothing")} />
        </div>
      ) : (
        <div ref={list} role="listbox" tabIndex={0} aria-label={t("todo.list")} className="min-h-0 flex-1 overflow-auto border-t border-border p-1 outline-none">
          {files.map((file) => (
            <div key={file.path} role="group" aria-label={file.relative}>
              <FileRow file={file} />
              {file.notes.map((note) => {
                const at = index++;
                return (
                  <div
                    key={note.line}
                    role="option"
                    aria-selected={at === chosen}
                    onClick={() => {
                      setActive(at);
                      go(note);
                    }}
                    className={cn("flex h-6 cursor-default items-center gap-3 rounded-control pr-2 pl-7 text-[12px]", at === chosen ? "bg-primary-soft" : "hover:bg-hover")}
                  >
                    <span className="w-10 shrink-0 text-right font-mono text-fg-subtle tabular-nums">{note.line + 1}</span>
                    <span className="min-w-0 flex-1 truncate text-fg">
                      <span className="font-medium text-warning">{note.word}</span> {note.text}
                    </span>
                  </div>
                );
              })}
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

function FileRow({ file }: { file: NoteFile }) {
  const { name, folder } = splitPath(file.relative);
  const mark = useDecoration(file.path);
  return (
    <div role="presentation" className="flex h-6 items-center gap-2 px-2 pt-1 text-[12px]">
      <FileText size={13} className="shrink-0 text-fg-muted" />
      <span className={cn("truncate font-medium", decorationClass(mark) || "text-fg")}>{name}</span>
      <span className="min-w-0 flex-1 truncate text-fg-subtle">{folder}</span>
      <span className="shrink-0 text-fg-subtle tabular-nums">{file.notes.length}</span>
    </div>
  );
}
