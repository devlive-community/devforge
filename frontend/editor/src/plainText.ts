// A document's text without a text editor, kept in step with the core like one: for editors that
// show something else than the text.

import { ChangeSet } from "@codemirror/state";

import { textDifference } from "./difference.ts";
import { DocumentSync, type SyncChannel } from "./sync.ts";

export interface PlainTextOptions {
  /** This window's label for the editor: changes with this source are its own. */
  me: string;
  version: number;
  text: string;
  channel: SyncChannel;
  /** Something else changed the text. */
  onChange(): void;
  onError?(reason: unknown): void;
}

export class PlainText {
  #text: string;
  readonly sync: DocumentSync;

  constructor(options: PlainTextOptions) {
    this.#text = options.text;
    this.sync = new DocumentSync({
      me: options.me,
      version: options.version,
      channel: options.channel,
      ...(options.onError ? { onError: options.onError } : {}),
      view: {
        apply: (changes) => {
          let next = "";
          let at = 0;
          changes.iterChanges((from, to, _fromB, _toB, inserted) => {
            next += this.#text.slice(at, from) + inserted.toString();
            at = to;
          });
          this.#text = next + this.#text.slice(at);
          options.onChange();
        },
        reset: (text) => {
          if (text === this.#text) return;
          this.#text = text;
          options.onChange();
        },
        length: () => this.#text.length,
      },
    });
  }

  get text(): string {
    return this.#text;
  }

  /** Makes `text` the text; only what differs goes to the core, undone together per `group`. */
  set(text: string, group: string | null): void {
    const change = textDifference(this.#text, text);
    if (!change) return;
    const changes = ChangeSet.of(change, this.#text.length);
    this.#text = text;
    this.sync.local(changes, group);
  }
}
