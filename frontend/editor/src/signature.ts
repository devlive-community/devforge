// Parameter info: the signatures of the call the cursor is in, shown above it, the parameter
// being typed in bold. It opens when a character the language takes is typed (`(` or `,`),
// when a method completion leaves the cursor in its parentheses, or when asked (Mod-p); it
// follows the cursor and closes when the cursor leaves the call, or on Escape.

import { type EditorState, type Extension, Prec, StateEffect, StateField } from "@codemirror/state";
import { EditorView, type Tooltip, type ViewUpdate, ViewPlugin, keymap, showTooltip } from "@codemirror/view";

import { outdated } from "./outdated.ts";

/** One signature a call may mean; ranges in UTF-16 of its label. */
export interface Signature {
  label: string;
  documentation?: string;
  parameters: [number, number][];
  activeParameter?: number;
}

/** The signatures of a call, `active` the one that fits best. */
export interface SignatureHelpAnswer {
  signatures: Signature[];
  active: number;
}

/** What parameter info needs of the document's language. */
export interface SignatureSource {
  /** The characters that ask as they are typed. */
  triggers(): string[];
  enabled(): boolean;
  ask(version: number, offset: number, trigger: string | null): Promise<SignatureHelpAnswer | null>;
  /** The version the core has with every local change, or `null` if it did not come. */
  settled(): Promise<number | null>;
  /** Says there are no parameters to show, when the user asked. */
  none?(): void;
}

interface Shown {
  pos: number;
  help: SignatureHelpAnswer;
}

const setSignatures = StateEffect.define<Shown | null>();

const signatures = StateField.define<Shown | null>({
  create: () => null,
  update(shown, tr) {
    for (const effect of tr.effects) if (effect.is(setSignatures)) return effect.value;
    if (shown && tr.docChanged) return { ...shown, pos: tr.changes.mapPos(shown.pos) };
    return shown;
  },
  provide: (field) =>
    showTooltip.compute([field], (state): Tooltip | null => {
      const shown = state.field(field);
      if (!shown) return null;
      return { pos: shown.pos, above: true, create: () => ({ dom: render(shown.help) }) };
    }),
});

/** The signatures shown, if any. */
export function shownSignatures(state: EditorState): SignatureHelpAnswer | null {
  return state.field(signatures, false)?.help ?? null;
}

/** The parameter the argument at the cursor goes to, in `signature`. */
function activeParameter(signature: Signature): number | undefined {
  const active = signature.activeParameter;
  if (active === undefined) return undefined;
  const count = signature.parameters.length;
  if (active < count) return active;
  // Past the last parameter: a varargs one takes the rest.
  const last = signature.parameters[count - 1];
  return last && signature.label.slice(last[0], last[1]).includes("...") ? count - 1 : undefined;
}

/** The pieces of `signature`'s label, the parameter being typed marked `active`. */
export function signatureParts(signature: Signature): { text: string; active: boolean }[] {
  const active = activeParameter(signature);
  const parts: { text: string; active: boolean }[] = [];
  let at = 0;
  signature.parameters.forEach(([start, end], n) => {
    if (start > at) parts.push({ text: signature.label.slice(at, start), active: false });
    parts.push({ text: signature.label.slice(start, end), active: n === active });
    at = end;
  });
  if (at < signature.label.length) parts.push({ text: signature.label.slice(at), active: false });
  return parts;
}

/** Whether the argument typed is past what `signature` takes. */
export function unfit(signature: Signature): boolean {
  return (
    signature.activeParameter !== undefined && signature.parameters.length > 0 && activeParameter(signature) === undefined
  );
}

function render(help: SignatureHelpAnswer): HTMLElement {
  const dom = document.createElement("div");
  dom.className = "cm-df-signatures";
  help.signatures.forEach((signature, index) => {
    const line = document.createElement("div");
    line.className = "cm-df-signature";
    if (index === help.active && help.signatures.length > 1) line.classList.add("cm-df-signature-active");
    if (unfit(signature)) line.classList.add("cm-df-signature-unfit");
    for (const part of signatureParts(signature)) {
      if (!part.active) {
        line.append(part.text);
        continue;
      }
      const parameter = document.createElement("span");
      parameter.className = "cm-df-signature-parameter";
      parameter.textContent = part.text;
      line.append(parameter);
    }
    dom.append(line);
  });
  return dom;
}

/** How long the cursor rests before the signatures follow it. */
const FOLLOW_MS = 120;

/** How often in a row it asks again when the user typed on. */
const MAX_LATE = 20;

/**
 * Asks for the signatures at the cursor and shows them; `trigger` the character typed that
 * asked, `asked` whether the user asked. False when there were none, `null` when the user
 * typed on before the answer came.
 */
async function ask(
  view: EditorView,
  source: SignatureSource,
  trigger: string | null,
  asked: boolean,
): Promise<boolean | null> {
  if (!source.enabled()) {
    if (asked) source.none?.();
    return false;
  }
  const version = await source.settled();
  if (version === null) return false;
  const head = view.state.selection.main.head;
  let help: SignatureHelpAnswer | null;
  try {
    help = await source.ask(version, head, trigger);
  } catch (reason) {
    if (!asked && outdated(reason)) return null;
    throw reason;
  }
  if (view.state.selection.main.head !== head) return null;
  const shown = view.state.field(signatures, false);
  if (!help || help.signatures.length === 0) {
    if (shown) view.dispatch({ effects: setSignatures.of(null) });
    if (asked) source.none?.();
    return false;
  }
  // It stays where it opened while the call is typed.
  view.dispatch({ effects: setSignatures.of({ pos: shown ? shown.pos : head, help }) });
  return true;
}

/** Shows the parameters of the call at the cursor (parameter info). */
export async function showSignatures(view: EditorView, source: SignatureSource): Promise<boolean> {
  return (await ask(view, source, null, true)) === true;
}

/** Hides the signatures shown, if any. */
function hideSignatures(view: EditorView): boolean {
  if (!view.state.field(signatures, false)) return false;
  view.dispatch({ effects: setSignatures.of(null) });
  return true;
}

/** The character typed last in `update`, or one a completion left the cursor after. */
function typed(update: ViewUpdate): string | null {
  let last: string | null = null;
  for (const tr of update.transactions) {
    if (!tr.isUserEvent("input.type") && !tr.isUserEvent("input.complete")) continue;
    tr.changes.iterChanges((_fromA, _toA, _fromB, _toB, inserted) => {
      const text = inserted.toString();
      if (text) last = text;
    });
  }
  if (last === null) return null;
  const text: string = last;
  // A completion such as `name()` leaves the cursor between the parentheses.
  const head = update.state.selection.main.head;
  const before = update.state.sliceDoc(head - 1, head);
  return text.length === 1 ? text : before === "(" ? "(" : null;
}

/** Parameter info for the document's language; `onError` hears what failed. */
export function signatureHelp(source: SignatureSource, onError: (reason: unknown) => void): Extension {
  const follow = ViewPlugin.fromClass(
    class {
      timer: ReturnType<typeof setTimeout> | undefined;
      gone = false;
      /** Times in a row an answer came too late. */
      late = 0;
      readonly view: EditorView;
      constructor(view: EditorView) {
        this.view = view;
      }
      update(update: ViewUpdate) {
        const character = typed(update);
        if (character !== null && source.triggers().includes(character)) {
          clearTimeout(this.timer);
          this.late = 0;
          this.ask(character);
          return;
        }
        if (update.state.field(signatures, false) && (update.docChanged || update.selectionSet)) {
          clearTimeout(this.timer);
          this.later();
        }
      }
      ask(trigger: string | null) {
        ask(this.view, source, trigger, false).then((shown) => {
          // Typed on meanwhile, as one does after `(`: asked again for where the cursor is now.
          this.late = shown === null ? this.late + 1 : 0;
          if (shown === null && !this.gone && this.late <= MAX_LATE) this.later();
        }, onError);
      }
      later() {
        clearTimeout(this.timer);
        this.timer = setTimeout(() => this.ask(null), FOLLOW_MS);
      }
      destroy() {
        this.gone = true;
        clearTimeout(this.timer);
      }
    },
  );
  return [
    signatures,
    follow,
    Prec.high(keymap.of([{ key: "Escape", run: hideSignatures }])),
    EditorView.domEventHandlers({
      blur: (_event, view) => {
        // Not when the focus goes into the tooltip itself.
        setTimeout(() => {
          if (!view.hasFocus) hideSignatures(view);
        }, 0);
        return false;
      },
    }),
  ];
}

/** A source of parameter info that asks `provider` about the document `sync` keeps. */
export function signatureSource(
  provider: {
    info(): { signatureHelp?: boolean; signatureTriggers?: string[] };
    signatureHelp?(version: number, offset: number, trigger: string | null): Promise<SignatureHelpAnswer | null>;
    none?(kind: "parameterInfo"): void;
  },
  settled: () => Promise<number | null>,
): SignatureSource {
  return {
    triggers: () => provider.info().signatureTriggers ?? [],
    enabled: () => Boolean(provider.info().signatureHelp && provider.signatureHelp),
    ask: (version, offset, trigger) => provider.signatureHelp?.(version, offset, trigger) ?? Promise.resolve(null),
    settled,
    none: () => provider.none?.("parameterInfo"),
  };
}
