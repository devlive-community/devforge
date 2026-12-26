// The desktop shell as this page reaches it. The page of a project that was added to another's
// window (crates/app/devforge-desktop/src/window_projects.rs) is in a frame, where the shell's
// own bridge is not: it goes through the page around it, which has put a `Host` in place.

import { Channel, invoke, isTauri } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type { InboundFrame, Transport } from "@devforge/protocol";

import type { Boot } from "./boot.ts";

type ShellWindow = ReturnType<typeof getCurrentWindow>;

export interface Host {
  boot(label: string): Boot | undefined;
  transport(label: string): Transport;
  inShell(): boolean;
  shellWindow(): ShellWindow;
  /** The page has drawn itself. */
  ready(label: string): void;
}

declare global {
  interface Window {
    __DEVFORGE_HOST__?: Host;
  }
}

/** The name of the parameter with the label of a page in a frame. */
export const PAGE_PARAMETER = "page";

/** The label of this page, when it is in a frame of another. */
export const framed: string | null = typeof window === "undefined" || window.parent === window ? null : new URLSearchParams(window.location.search).get(PAGE_PARAMETER);

/** The page around this one, if there is one. */
export const host: Host | undefined = framed === null ? undefined : window.parent.__DEVFORGE_HOST__;

/** Whether the page runs in the desktop shell. */
export function inShell(): boolean {
  return host ? host.inShell() : isTauri();
}

/** The window the page is in. */
export function shellWindow(): ShellWindow {
  return host ? host.shellWindow() : getCurrentWindow();
}

/** The label of the page's session. */
export function pageLabel(): string {
  if (framed !== null) return framed;
  return isTauri() ? getCurrentWindow().label : "web";
}

/** The way to the core for the page `label`; this one without. */
export function shellTransport(label?: string): Transport {
  const page = label === undefined ? {} : { page: label };
  return {
    async connect(receive) {
      const channel = new Channel<InboundFrame>();
      channel.onmessage = receive;
      await invoke("dfp_connect", { ...page, channel });
    },
    async send(message) {
      await invoke("dfp_send", { ...page, message });
    },
  };
}

/** `frame` with a buffer of this page: one of another page is no `ArrayBuffer` here. */
export function ownFrame(frame: InboundFrame): InboundFrame {
  if (Object.prototype.toString.call(frame) !== "[object ArrayBuffer]" || frame instanceof ArrayBuffer) return frame;
  const bytes = new Uint8Array(frame as unknown as ArrayBuffer);
  return Uint8Array.from(bytes).buffer;
}

/** The way to the core for this page. */
export function transport(): Transport {
  if (!host || framed === null) return shellTransport();
  const through = host.transport(framed);
  return {
    connect: (receive) => through.connect((frame) => receive(ownFrame(frame))),
    send: (message) => through.send(message),
  };
}

/** Lets the empty part of the title bar move the window: the shell sees to it only in the outer page. */
export function dragInFrame(): void {
  if (!host) return;
  document.addEventListener("mousedown", (event) => {
    if (event.button !== 0 || !(event.target as Element).hasAttribute?.("data-tauri-drag-region") || !inShell()) return;
    event.preventDefault();
    if (event.detail === 2) void shellWindow().toggleMaximize();
    else if (event.detail === 1) void shellWindow().startDragging();
  });
}
