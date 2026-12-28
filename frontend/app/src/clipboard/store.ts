// What was copied lately in the IDE, to paste it again. It is kept in memory only, never on
// disk: copied text may be secret. The pages of all projects share it.

import { create } from "zustand";

import { core } from "../dfp.ts";
import { joined, remembered } from "./history.ts";

interface Clipboard {
  history: readonly string[];
  /** Whether the list shows. */
  open: boolean;
  /** Where the focus was when it was opened: there the chosen text goes. */
  target: HTMLElement | null;
}

export const useClipboard = create<Clipboard>(() => ({ history: [], open: false, target: null }));

type Message = { kind: "copied"; text: string } | { kind: "forgotten"; text: string } | { kind: "ask" } | { kind: "all"; history: readonly string[] };

const others = new BroadcastChannel("devforge.clipboard");

const add = (text: string) => useClipboard.setState(({ history }) => ({ history: remembered(history, text) }));
const drop = (text: string) => useClipboard.setState(({ history }) => ({ history: history.filter((other) => other !== text) }));
const tell = (message: Message) => others.postMessage(message);

/** Keeps `text`, which was copied. */
function remember(text: string): void {
  if (!text) return;
  add(text);
  tell({ kind: "copied", text });
}

/** Takes `text` off the list. */
export function forget(text: string): void {
  drop(text);
  tell({ kind: "forgotten", text });
}

/** What a copy or cut puts on the clipboard: what its handler put there, else the selected text. */
function copiedBy(event: ClipboardEvent): string {
  const given = event.clipboardData?.getData("text/plain");
  if (given || event.defaultPrevented) return given ?? "";
  const field = event.target;
  if (field instanceof HTMLTextAreaElement || field instanceof HTMLInputElement) {
    if (field instanceof HTMLInputElement && field.type === "password") return "";
    return field.value.slice(field.selectionStart ?? 0, field.selectionEnd ?? 0);
  }
  return window.getSelection()?.toString() ?? "";
}

/** Whether a paste of `text` was sent to `target` and something there takes it. */
function pasted(target: HTMLElement, text: string): boolean {
  if (!target.isConnected) return false;
  target.focus();
  const data = new DataTransfer();
  data.setData("text/plain", text);
  const event = new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true });
  // Editors and terminals take it themselves; a terminal only keeps it from going further.
  let through = false;
  const arrived = () => (through = true);
  window.addEventListener("paste", arrived, { once: true });
  target.dispatchEvent(event);
  window.removeEventListener("paste", arrived);
  if (event.defaultPrevented || !through) return true;
  return document.execCommand("insertText", false, text);
}

/** Closes the list and pastes `text` where the focus was; false when that takes no text. */
export function choose(text: string): boolean {
  const { target } = useClipboard.getState();
  useClipboard.setState({ open: false, target: null });
  // Pasting again pastes it too. The page may not be allowed to.
  navigator.clipboard?.writeText(text).catch(() => remember(text));
  return target !== null && pasted(target, text);
}

/** Closes the list; the focus goes back where it was. */
export function close(): void {
  const { target } = useClipboard.getState();
  useClipboard.setState({ open: false, target: null });
  target?.focus();
}

/** Follows what is copied here and in the pages of other projects, and the menu's request. */
export async function connectClipboard(): Promise<void> {
  others.onmessage = ({ data }: MessageEvent<Message>) => {
    if (data.kind === "copied") add(data.text);
    else if (data.kind === "forgotten") drop(data.text);
    else if (data.kind === "ask") tell({ kind: "all", history: useClipboard.getState().history });
    else useClipboard.setState(({ history }) => ({ history: joined(history, data.history) }));
  };
  tell({ kind: "ask" });
  const copied = (event: ClipboardEvent) => remember(copiedBy(event));
  window.addEventListener("copy", copied);
  window.addEventListener("cut", copied);
  // Text from another application is known once it is pasted here.
  window.addEventListener("paste", (event) => remember(event.clipboardData?.getData("text/plain") ?? ""), true);
  // Buttons that copy, plugins' too, use this one.
  const clipboard = navigator.clipboard;
  if (clipboard) {
    const write = clipboard.writeText.bind(clipboard);
    clipboard.writeText = async (text) => {
      await write(text);
      remember(text);
    };
  }
  const client = await core();
  client?.subscribe("clipboard/open", () => {
    if (useClipboard.getState().open) return;
    const focused = document.activeElement;
    useClipboard.setState({ open: true, target: focused instanceof HTMLElement && focused !== document.body ? focused : null });
  });
}
