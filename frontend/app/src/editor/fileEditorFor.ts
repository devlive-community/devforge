/** An editor a plugin brings (crates/app/devforge-desktop/src/file_editors.rs). */
export interface FileEditorInfo {
  plugin: string;
  version: string;
  id: string;
  /** The plugin's translation key. */
  title: string;
  extensions: string[];
  module: string;
}

/** The first of `editors` that takes the name of the file at `path`. */
export function editorFor(editors: readonly FileEditorInfo[], path: string): FileEditorInfo | null {
  const name = path.toLowerCase();
  return editors.find(({ extensions }) => extensions.some((end) => name.endsWith(end))) ?? null;
}
