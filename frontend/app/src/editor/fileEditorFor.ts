/** An editor a plugin brings (crates/app/devforge-desktop/src/file_editors.rs). */
export interface FileEditorInfo {
  plugin: string;
  version: string;
  id: string;
  /** The plugin's translation key. */
  title: string;
  extensions: string[];
  module: string;
  /** For files that are not text. */
  binary?: boolean;
  /** What gives the text of such a file. */
  textModule?: string;
}

/**
 * The first of `editors` that takes the name of the file at `path`, among those for text or for
 * other files; of the latter, one for its kind goes before one for any.
 */
export function editorFor(editors: readonly FileEditorInfo[], path: string, binary = false): FileEditorInfo | null {
  const name = path.toLowerCase();
  const fitting = editors.filter((editor) => (editor.binary ?? false) === binary);
  const own = fitting.find(({ extensions }) => extensions.some((end) => name.endsWith(end)));
  return own ?? (binary ? fitting.find(({ extensions }) => extensions.length === 0) : undefined) ?? null;
}
