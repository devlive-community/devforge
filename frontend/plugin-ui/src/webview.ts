// The bridge between a plugin's sandboxed page and the host.
//
// A plugin page runs in a frame with no origin of its own: it cannot reach the host page, its
// storage or the core. It talks to the host with `postMessage` only:
//
//   page → host  { channel: "devforge", kind: "ready" }
//                { channel: "devforge", kind: "run", id: 1, command: "maven.reload", args: … }
//   host → page  { channel: "devforge", kind: "result", id: 1, ok: true, value: … }
//                { channel: "devforge", kind: "result", id: 1, ok: false, error: { code } }
//                { channel: "devforge", kind: "theme", dark: true, variables: { "--df-fg": … } }
//                { channel: "devforge", kind: "locale", locale: "zh-CN" }
//
// A page may run only its own plugin's commands; the core checks that. The host sends the
// theme's design variables, so a page styles itself with `var(--df-…)` like everything else.

export const CHANNEL = "devforge";

/** Commands a page may have waiting at once; more are refused until some finish. */
export const MAX_PENDING = 32;

export type FrameMessage = { kind: "ready" } | { kind: "run"; id: number; command: string; args: unknown };

export type HostMessage =
  | { channel: typeof CHANNEL; kind: "result"; id: number; ok: true; value: unknown }
  | { channel: typeof CHANNEL; kind: "result"; id: number; ok: false; error: { code: string } }
  | { channel: typeof CHANNEL; kind: "theme"; dark: boolean; variables: Record<string, string> }
  | { channel: typeof CHANNEL; kind: "locale"; locale: string };

/** A message from a page, if it is one of the bridge's; anything else is ignored. */
export function parseFrameMessage(data: unknown): FrameMessage | null {
  if (typeof data !== "object" || data === null) return null;
  const message = data as Record<string, unknown>;
  if (message.channel !== CHANNEL) return null;
  if (message.kind === "ready") return { kind: "ready" };
  if (
    message.kind === "run" &&
    typeof message.id === "number" &&
    Number.isSafeInteger(message.id) &&
    typeof message.command === "string" &&
    /^[A-Za-z0-9_.:-]{1,200}$/.test(message.command)
  ) {
    return { kind: "run", id: message.id, command: message.command, args: message.args ?? null };
  }
  return null;
}

function codeOf(reason: unknown): string {
  const error = (reason as { error?: { code?: unknown } } | null)?.error;
  return typeof error?.code === "string" ? error.code : "webview.run-failed";
}

export class WebviewBridge {
  readonly #post: (message: HostMessage) => void;
  readonly #run: (command: string, args: unknown) => Promise<unknown>;
  readonly #onReady: () => void;
  #pending = 0;

  constructor(options: {
    post: (message: HostMessage) => void;
    run: (command: string, args: unknown) => Promise<unknown>;
    onReady: () => void;
  }) {
    this.#post = options.post;
    this.#run = options.run;
    this.#onReady = options.onReady;
  }

  /** Handles a message the page sent. */
  handle(data: unknown): void {
    const message = parseFrameMessage(data);
    if (!message) return;
    if (message.kind === "ready") {
      this.#onReady();
      return;
    }
    const { id } = message;
    if (this.#pending >= MAX_PENDING) {
      this.#post({ channel: CHANNEL, kind: "result", id, ok: false, error: { code: "webview.busy" } });
      return;
    }
    this.#pending += 1;
    this.#run(message.command, message.args).then(
      (value) => this.#post({ channel: CHANNEL, kind: "result", id, ok: true, value }),
      (reason: unknown) => this.#post({ channel: CHANNEL, kind: "result", id, ok: false, error: { code: codeOf(reason) } }),
    ).finally(() => {
      this.#pending -= 1;
    });
  }

  theme(dark: boolean, variables: Record<string, string>): void {
    this.#post({ channel: CHANNEL, kind: "theme", dark, variables });
  }

  locale(locale: string): void {
    this.#post({ channel: CHANNEL, kind: "locale", locale });
  }
}

/** The design variables (`--df-…`) of a computed style, by name. */
export function themeVariables(style: { length: number; item(index: number): string; getPropertyValue(name: string): string }): Record<string, string> {
  const variables: Record<string, string> = {};
  for (let i = 0; i < style.length; i += 1) {
    const name = style.item(i);
    if (name.startsWith("--df-")) variables[name] = style.getPropertyValue(name).trim();
  }
  return variables;
}
