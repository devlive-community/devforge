// The code editor: a CodeMirror view over a document the core owns.

export { DocumentSync, fromChanges, toChanges } from "./sync.ts";
export type { ChangedParams, Change, DocumentInfo, SyncChannel, SyncView } from "./sync.ts";
export { createEditor, type Editor, type EditorOptions } from "./editor.ts";
