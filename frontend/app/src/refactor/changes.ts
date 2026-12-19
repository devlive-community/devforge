// What the refactoring preview works out on its own: which changes the user left out, what a
// file looks like with only the edits kept, and whether the change set can be applied.

/** One replacement of a file's text, in bytes of the text before the change. */
export interface TextChange {
  id: string;
  start: number;
  end: number;
  text: string;
}

/** A file's change in the preview, as the core describes it. */
export interface FilePreview {
  id: string;
  path: string;
  kind: "edit" | "create" | "move" | "delete";
  to?: string;
  edits: EditPreview[];
  before: string | null;
  after: string | null;
}

/** One edit's line before and after it. */
export interface EditPreview {
  id: string;
  line: number;
  category: "code" | "comment" | "string" | "text";
  before: string;
  after: string;
  /** The changed characters of `before` and of `after`, `[from, to)`. */
  removed: [number, number];
  added: [number, number];
}

export interface Conflict {
  severity: "error" | "warning";
  key: string;
  params: Record<string, unknown>;
  path?: string;
}

export interface Preview {
  files: FilePreview[];
  conflicts: Conflict[];
}

/** A file's state in the tree: every edit kept, none, or some. */
export function fileState(file: FilePreview, excluded: ReadonlySet<string>): boolean | "mixed" {
  if (excluded.has(file.id)) return false;
  if (file.edits.length === 0) return true;
  const kept = file.edits.filter((edit) => !excluded.has(edit.id)).length;
  if (kept === 0) return false;
  return kept === file.edits.length ? true : "mixed";
}

/** `excluded` with the file (and all its edits) kept or left out. */
export function setFile(file: FilePreview, excluded: ReadonlySet<string>, keep: boolean): Set<string> {
  const next = new Set(excluded);
  for (const id of [file.id, ...file.edits.map((edit) => edit.id)]) {
    if (keep) next.delete(id);
    else next.add(id);
  }
  return next;
}

/** `excluded` with one edit kept or left out; the file goes with its last edit. */
export function setEdit(file: FilePreview, editId: string, excluded: ReadonlySet<string>, keep: boolean): Set<string> {
  const next = new Set(excluded);
  if (keep) {
    next.delete(editId);
    next.delete(file.id);
  } else {
    next.add(editId);
  }
  return next;
}

/** How many files the change set would still touch. */
export function keptFiles(files: readonly FilePreview[], excluded: ReadonlySet<string>): number {
  return files.filter((file) => fileState(file, excluded) !== false).length;
}

/** Whether it can be applied: something kept and no conflict of severity error. */
export function canApply(preview: Preview, excluded: ReadonlySet<string>): boolean {
  return keptFiles(preview.files, excluded) > 0 && !preview.conflicts.some((c) => c.severity === "error");
}

const encoder = new TextEncoder();
const decoder = new TextDecoder();

/** `text` with the kept `edits` (byte offsets of its UTF-8) applied. */
export function withEdits(text: string, edits: readonly TextChange[], excluded: ReadonlySet<string>): string {
  const bytes = encoder.encode(text);
  const kept = edits.filter((edit) => !excluded.has(edit.id)).sort((a, b) => a.start - b.start);
  const parts: Uint8Array[] = [];
  let at = 0;
  for (const edit of kept) {
    parts.push(bytes.subarray(at, edit.start), encoder.encode(edit.text));
    at = edit.end;
  }
  parts.push(bytes.subarray(at));
  const joined = new Uint8Array(parts.reduce((sum, part) => sum + part.length, 0));
  let offset = 0;
  for (const part of parts) {
    joined.set(part, offset);
    offset += part.length;
  }
  return decoder.decode(joined);
}

/** The file's name and the folder it is in. */
export function splitPath(path: string): { name: string; folder: string } {
  const at = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  return { name: path.slice(at + 1), folder: at > 0 ? path.slice(0, at) : "" };
}
