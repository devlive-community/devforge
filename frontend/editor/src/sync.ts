// Keeps an editor's copy of a document in step with the core's
// (crates/app/devforge-desktop/src/documents.rs).
//
// Typing applies at once; the changes go to the core one batch at a time, each against the
// version it was made on. While a batch is on its way, further typing waits in `pending`.
// A change from elsewhere (undo in the core, another window, a plugin) arrives as a
// notification for the next version; local changes not yet accepted are rebased over it the
// way collaborative editors do, and it is mapped over them before it is shown. The window's
// own changes come back as notifications too: that confirms the batch on its way. Anything
// that does not fit (a missed version, a refused batch that cannot be retried) ends in a
// resync from the core's text.

import { ChangeSet } from "@codemirror/state";

/** One replacement in UTF-16 offsets of the text before the change. */
export interface Change {
  from: number;
  to: number;
  insert: string;
}

/** What `document/changed` carries. */
export interface ChangedParams {
  id: number;
  version: number;
  changes: Change[];
  origin: string;
  source: string | null;
  dirty: boolean;
}

/** How a text file is stored. */
export interface TextFormat {
  /** Its WHATWG name, such as `UTF-8` or `GBK`. */
  encoding: string;
  bom: boolean;
  lineSeparator: "lf" | "crLf" | "cr";
}

export interface DocumentInfo {
  id: number;
  path: string;
  name: string;
  version: number;
  text: string;
  dirty: boolean;
  lossy: boolean;
  /** How the file is stored; missing for what is not text. */
  format?: TextFormat;
  /** A file of a plugin's file system, such as decompiled source: it cannot be changed. */
  readonly: boolean;
  /** The ways to show the file (its source, its bytecode...) when there are several. */
  views: DocumentView[];
}

/** One way to show a file: its title is the plugin's translation key. */
export interface DocumentView {
  plugin: string;
  title: string;
  path: string;
}

/** How the sync reaches the core. */
export interface SyncChannel {
  edit(
    version: number,
    changes: Change[],
    group: string | null,
  ): Promise<{ version: number }>;
  get(): Promise<DocumentInfo>;
}

/** How the sync changes what the editor shows, without the changes coming back as typing. */
export interface SyncView {
  /** `origin`: why the core changed the text. */
  apply(changes: ChangeSet, origin: string): void;
  reset(text: string): void;
  length(): number;
}

/** A change set as the protocol writes it. */
export function toChanges(changes: ChangeSet): Change[] {
  const out: Change[] = [];
  changes.iterChanges((fromA, toA, _fromB, _toB, inserted) => {
    out.push({ from: fromA, to: toA, insert: inserted.toString() });
  });
  return out;
}

/** Protocol changes on a text of `length` as a change set. */
export function fromChanges(changes: Change[], length: number): ChangeSet {
  return ChangeSet.of(
    changes.map((change) => ({
      from: change.from,
      to: change.to,
      insert: change.insert,
    })),
    length,
  );
}

interface Batch {
  /** Stays the same when the batch is rebased. */
  token: number;
  changes: ChangeSet;
  group: string | null;
}

export class DocumentSync {
  readonly #me: string;
  readonly #channel: SyncChannel;
  readonly #view: SyncView;
  #version: number;
  #inflight: Batch | null = null;
  #pending: Batch | null = null;
  #resyncing = false;
  #disposed = false;
  #nextToken = 0;
  /** The batch on its way was refused before the change that beat it arrived. */
  #retry = false;
  readonly #versionListeners = new Set<(version: number) => void>();
  #onError: (reason: unknown) => void;

  constructor(options: {
    /** This window's label: changes with this source are our own. */
    me: string;
    version: number;
    channel: SyncChannel;
    view: SyncView;
    onError?: (reason: unknown) => void;
  }) {
    this.#me = options.me;
    this.#version = options.version;
    this.#channel = options.channel;
    this.#view = options.view;
    this.#onError = options.onError ?? (() => {});
  }

  /** The core version the editor's text is based on. */
  get version(): number {
    return this.#version;
  }

  /** Local changes the core has not confirmed, relative to `version`; `null` if none. */
  unconfirmed(): ChangeSet | null {
    const inflight = this.#inflight?.changes ?? null;
    const pending = this.#pending?.changes ?? null;
    if (inflight && pending) return inflight.compose(pending);
    return inflight ?? pending;
  }

  /** Calls `listener` whenever `version` changes; returns how to stop. */
  onVersion(listener: (version: number) => void): () => void {
    this.#versionListeners.add(listener);
    return () => this.#versionListeners.delete(listener);
  }

  #versionChanged(): void {
    for (const listener of this.#versionListeners) listener(this.#version);
  }

  /** Whether every local change has reached the core. */
  get settled(): boolean {
    return this.#inflight === null && this.#pending === null;
  }

  /** Records typing, already applied in the editor. */
  local(changes: ChangeSet, group: string | null): void {
    if (changes.empty || this.#disposed) return;
    const pending = this.#pending;
    // A new group starts a new batch so the core can undo it separately.
    if (pending) {
      // Typing while a batch is on its way joins the waiting batch (and its undo group).
      this.#pending = { ...pending, changes: pending.changes.compose(changes) };
    } else {
      this.#nextToken += 1;
      this.#pending = { token: this.#nextToken, changes, group };
    }
    this.#flush();
  }

  /** Takes a `document/changed` notification for this document. */
  remote(params: ChangedParams): void {
    if (this.#disposed || this.#resyncing) return;
    if (params.version <= this.#version) return;
    if (params.version !== this.#version + 1) {
      void this.#resync();
      return;
    }
    if (params.source === this.#me) {
      // Our own batch, accepted.
      if (!this.#inflight) {
        void this.#resync();
        return;
      }
      this.#version = params.version;
      this.#versionChanged();
      this.#inflight = null;
      this.#flush();
      return;
    }
    const base =
      this.#inflight?.changes.length ??
      this.#pending?.changes.length ??
      this.#view.length();
    let incoming: ChangeSet;
    try {
      incoming = fromChanges(params.changes, base);
    } catch (reason) {
      this.#onError(reason);
      void this.#resync();
      return;
    }
    // At the same place, what was typed goes first: a line end that saving puts after the text
    // stays after it.
    if (this.#inflight) {
      const local = this.#inflight.changes;
      this.#inflight = { ...this.#inflight, changes: local.map(incoming, true) };
      incoming = incoming.map(local);
    }
    if (this.#pending) {
      const local = this.#pending.changes;
      this.#pending = { ...this.#pending, changes: local.map(incoming, true) };
      incoming = incoming.map(local);
    }
    this.#version = params.version;
    this.#view.apply(incoming, params.origin);
    this.#versionChanged();
    if (this.#retry && this.#inflight) {
      this.#retry = false;
      this.#send(this.#inflight);
    }
  }

  /** Takes the core's current text, dropping local changes not yet sent. */
  resync(): Promise<void> {
    return this.#resync();
  }

  /** Stops talking to the core. */
  dispose(): void {
    this.#disposed = true;
  }

  #flush(): void {
    if (this.#inflight || !this.#pending || this.#resyncing || this.#disposed)
      return;
    this.#inflight = this.#pending;
    this.#pending = null;
    this.#send(this.#inflight);
  }

  #send(batch: Batch): void {
    const base = this.#version;
    const ours = () => this.#inflight?.token === batch.token;
    this.#channel.edit(base, toChanges(batch.changes), batch.group).then(
      (result) => {
        // The echo may have confirmed the batch already.
        if (!ours()) return;
        this.#version = result.version;
        this.#versionChanged();
        this.#inflight = null;
        this.#flush();
      },
      (reason: unknown) => {
        if (!ours()) return;
        // Something else landed first. Once its notification has arrived the batch is rebased
        // over it and goes again; if it has not arrived yet, the batch waits for it.
        if (isConflict(reason) && this.#inflight) {
          if (this.#version > base) this.#send(this.#inflight);
          else this.#retry = true;
          return;
        }
        this.#onError(reason);
        void this.#resync();
      },
    );
  }

  async #resync(): Promise<void> {
    if (this.#resyncing || this.#disposed) return;
    this.#resyncing = true;
    try {
      const info = await this.#channel.get();
      if (this.#disposed) return;
      this.#inflight = null;
      this.#pending = null;
      this.#retry = false;
      this.#version = info.version;
      this.#view.reset(info.text);
      this.#versionChanged();
    } catch (reason) {
      this.#onError(reason);
    } finally {
      this.#resyncing = false;
    }
  }
}

function isConflict(reason: unknown): boolean {
  if (typeof reason !== "object" || reason === null) return false;
  const error = (reason as { error?: { code?: unknown } }).error;
  return error?.code === "document.version-conflict";
}
