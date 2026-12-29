import { createDiffView } from "@devforge/editor";
import { Badge, Button, Checkbox, Modal } from "@devforge/ui";
import { useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";

import { boot } from "../boot.ts";
import { pluginText } from "../i18n.ts";
import { canApply, fileState, keptFiles, setEdit, setFile, splitPath, withEdits, type FilePreview } from "./changes.ts";
import { applyRefactoring, closeRefactoring, editsOf, setExcluded, useRefactor } from "./store.ts";

/** `path` as seen from the project, when it is in it. */
function inProject(path: string): string {
  const { view } = boot();
  const root = view.kind === "project" ? view.project.path : null;
  const under = root !== null && path.startsWith(root) && /^[\\/]/.test(path.slice(root.length));
  return under ? path.slice(root.length + 1) : path;
}

/** A message key of the plugin that made the change set, or of the app. */
function useMessage(plugin: string | null) {
  const { t } = useTranslation();
  // The core's own conflicts (`refactor.*`) are the app's whoever made the change set.
  return (key: string, params: Record<string, unknown> = {}) =>
    plugin && !key.startsWith("refactor.") ? pluginText(plugin, key, params) : String(t(key as never, params as never));
}

/** The file before and after the edits kept, side by side. */
function Comparison({ before, after }: { before: string; after: string }) {
  const { t } = useTranslation();
  const host = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!host.current) return;
    const view = createDiffView(host.current, before, after, t("diff.unchanged", { count: "$" }));
    return () => view.destroy();
  }, [before, after, t]);
  return <div ref={host} className="relative min-h-0 flex-1 overflow-auto [&_.cm-mergeView]:h-full" />;
}

/** A line with the changed characters marked. */
function Marked({ text, range, tone }: { text: string; range: [number, number]; tone: "added" | "removed" }) {
  const [from, to] = range;
  const mark = tone === "added" ? "bg-success-soft text-success" : "bg-danger-soft text-danger line-through";
  return (
    <span className="truncate font-mono">
      {text.slice(0, from).trimStart()}
      <span className={mark}>{text.slice(from, to)}</span>
      {text.slice(to)}
    </span>
  );
}

function FileRow({ file, selected, onSelect }: { file: FilePreview; selected: boolean; onSelect: () => void }) {
  const { t } = useTranslation();
  const excluded = useRefactor((state) => state.excluded);
  const { name, folder } = splitPath(inProject(file.path));
  const state = fileState(file, excluded);
  return (
    <div>
      <div
        role="treeitem"
        aria-selected={selected}
        onClick={onSelect}
        className={`flex cursor-default items-center gap-2 px-2 py-1 text-[13px] ${selected ? "bg-active" : "hover:bg-hover"}`}
      >
        <span onClick={(event) => event.stopPropagation()}>
          <Checkbox checked={state} onCheckedChange={(keep) => setExcluded(setFile(file, excluded, keep))} />
        </span>
        <Badge tone={file.kind === "delete" ? "danger" : file.kind === "create" ? "success" : file.kind === "move" ? "warning" : "neutral"}>
          {t(`refactor.kind.${file.kind}` as never)}
        </Badge>
        <span className="max-w-[70%] shrink-0 truncate">{name}</span>
        {file.kind === "move" && file.to ? <span className="truncate text-xs text-fg-muted">→ {splitPath(file.to).name}</span> : null}
        <span className="ml-auto min-w-0 truncate text-xs text-fg-subtle" title={file.path}>
          {folder}
        </span>
      </div>
      {file.edits.map((edit) => (
        <div
          key={edit.id}
          onClick={onSelect}
          className="flex cursor-default items-center gap-2 py-0.5 pl-9 pr-2 text-xs hover:bg-hover"
        >
          <span onClick={(event) => event.stopPropagation()}>
            <Checkbox
              checked={!excluded.has(edit.id) && !excluded.has(file.id)}
              onCheckedChange={(keep) => setExcluded(setEdit(file, edit.id, excluded, keep))}
            />
          </span>
          <span className="w-10 shrink-0 text-right tabular-nums text-fg-subtle">{edit.line + 1}</span>
          <Marked text={edit.after} range={edit.added} tone="added" />
          {edit.category !== "code" ? <Badge>{t(`refactor.category.${edit.category}` as never)}</Badge> : null}
        </div>
      ))}
    </div>
  );
}

function Body() {
  const { t } = useTranslation();
  const shown = useRefactor((state) => state.shown);
  const excluded = useRefactor((state) => state.excluded);
  const applying = useRefactor((state) => state.applying);
  const message = useMessage(shown?.plugin ?? null);
  const [selected, setSelected] = useState<string | null>(shown?.preview.files[0]?.id ?? null);
  const edits = useMemo(() => (shown ? editsOf(shown.changeSet) : new Map()), [shown]);
  if (!shown) return null;
  const { preview, wording } = shown;
  const file = preview.files.find((f) => f.id === selected) ?? null;
  const before = file?.before ?? "";
  const after = file && file.kind === "edit" && file.before !== null ? withEdits(file.before, edits.get(file.id) ?? [], excluded.has(file.id) ? new Set(file.edits.map((e) => e.id)) : excluded) : (file?.after ?? "");
  const errors = preview.conflicts.filter((c) => c.severity === "error");
  const warnings = preview.conflicts.filter((c) => c.severity === "warning");
  const kept = keptFiles(preview.files, excluded);

  return (
    <div className="flex h-[min(680px,calc(100vh-120px))] flex-col">
      {errors.length > 0 || warnings.length > 0 ? (
        <div className="flex max-h-40 shrink-0 flex-col gap-2 overflow-auto border-b border-border px-3 py-2 text-xs">
          {[
            { list: errors, tone: "text-danger", title: t("refactor.errors", { count: errors.length }) },
            { list: warnings, tone: "text-warning", title: t("refactor.warnings", { count: warnings.length }) },
          ]
            .filter((group) => group.list.length > 0)
            .map((group) => (
              <div key={group.tone} role="alert">
                <div className={`font-medium ${group.tone}`}>{group.title}</div>
                <ul className="list-disc pl-5 text-fg">
                  {group.list.map((c, i) => (
                    <li key={i}>{message(c.key, c.params)}</li>
                  ))}
                </ul>
              </div>
            ))}
        </div>
      ) : null}
      <div className="flex min-h-0 flex-1">
        <div role="tree" aria-label={t("refactor.changes")} className="w-[42%] min-w-64 overflow-auto border-r border-border py-1">
          {preview.files.map((f) => (
            <FileRow key={f.id} file={f} selected={f.id === selected} onSelect={() => setSelected(f.id)} />
          ))}
        </div>
        <div className="flex min-w-0 flex-1 flex-col">
          {file === null ? (
            <div className="p-4 text-sm text-fg-muted">{t("refactor.choose")}</div>
          ) : file.kind === "move" ? (
            <div className="p-4 text-sm">{t("refactor.moves", { from: file.path, to: file.to ?? "" })}</div>
          ) : (
            <Comparison key={file.id} before={before} after={file.kind === "delete" ? "" : after} />
          )}
        </div>
      </div>
      <div className="flex shrink-0 items-center gap-2 border-t border-border px-3 py-2">
        <span className="text-xs text-fg-muted">{t("refactor.summary", { count: kept })}</span>
        <span className="flex-1" />
        <Button variant="ghost" disabled={applying} onClick={closeRefactoring}>
          {t("common.cancel")}
        </Button>
        <Button variant="primary" loading={applying} disabled={!canApply(preview, excluded)} onClick={() => void applyRefactoring()}>
          {t(wording === "change" ? "refactor.applyChange" : "refactor.apply")}
        </Button>
      </div>
    </div>
  );
}

/** A change set shown before it is applied: each file and edit, kept or left out, compared. */
export function RefactorPreview() {
  const { t } = useTranslation();
  const shown = useRefactor((state) => state.shown);
  const message = useMessage(shown?.plugin ?? null);
  const title = shown?.changeSet.title ? message(shown.changeSet.title, shown.changeSet.titleParams ?? {}) : t("refactor.title");
  return (
    <Modal open={shown !== null} onOpenChange={(next) => !next && closeRefactoring()} title={title} closeLabel={t("common.close")} size="xl" dismissible={false}>
      {shown ? <Body key={shown.changeSet.changes.map((c) => c.id).join()} /> : null}
    </Modal>
  );
}
