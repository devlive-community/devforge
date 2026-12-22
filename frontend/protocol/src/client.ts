// A DevForge Protocol client over any transport. It correlates requests with responses,
// forwards stream chunks and bulk bytes to the request they belong to, and hands server
// notifications to subscribers. The transport decides how frames travel (the desktop shell
// uses a Tauri channel).

import type { ClientHello, DfpError, Message, RequestId, ServerHello } from "./generated.ts";
import { INITIALIZE, PROTOCOL_VERSION } from "./generated.ts";

/** A frame from the core: one decoded message, or bulk bytes (8-byte big-endian request id first). */
export type InboundFrame = Message | ArrayBuffer;

export interface Transport {
  /** Starts a new session; every frame the core sends goes to `receive`. */
  connect(receive: (frame: InboundFrame) => void): Promise<void>;
  /** Sends one JSON-encoded message. Rejects with a `DfpError` when it cannot be delivered. */
  send(message: string): Promise<void>;
}

/** A request the core answered with an error, or that could not reach the core. */
export class RequestFailed extends Error {
  readonly error: DfpError;

  constructor(error: DfpError) {
    super(error.code);
    this.name = "RequestFailed";
    this.error = error;
  }

  // Plugins' UI modules read a failed call as `{ code, params }`.
  get code(): string {
    return this.error.code;
  }

  get params(): DfpError["params"] {
    return this.error.params;
  }
}

export interface RequestOptions {
  /** Aborting sends `cancel`; the promise still settles with the core's final answer. */
  signal?: AbortSignal;
  /** Partial results, in order. */
  onChunk?: (chunk: unknown, seq: number) => void;
  /** Bulk data sent for this request. */
  onBytes?: (bytes: Uint8Array) => void;
}

interface Pending {
  resolve: (value: unknown) => void;
  reject: (reason: RequestFailed) => void;
  options: RequestOptions;
}

type NotificationHandler = (params: unknown) => void;

function asFailure(reason: unknown): RequestFailed {
  if (reason instanceof RequestFailed) return reason;
  if (typeof reason === "object" && reason !== null && "code" in reason && typeof reason.code === "string") {
    return new RequestFailed(reason as DfpError);
  }
  return new RequestFailed({ code: "protocol.transport.closed" });
}

/** Splits bulk bytes into the request id and the payload. */
export function splitBulk(frame: ArrayBuffer): { id: RequestId; bytes: Uint8Array } | undefined {
  if (frame.byteLength < 8) return undefined;
  const id = Number(new DataView(frame).getBigUint64(0, false));
  return { id, bytes: new Uint8Array(frame, 8) };
}

export class DfpClient {
  readonly #transport: Transport;
  readonly #pending = new Map<RequestId, Pending>();
  readonly #subscribers = new Map<string, Set<NotificationHandler>>();
  #nextId = 0;
  #server: ServerHello | undefined;

  private constructor(transport: Transport) {
    this.#transport = transport;
  }

  /** Connects and performs the `session/initialize` handshake. */
  static async connect(
    transport: Transport,
    hello: Omit<ClientHello, "protocolVersion">,
  ): Promise<DfpClient> {
    const client = new DfpClient(transport);
    await transport.connect((frame) => client.#receive(frame));
    const params: ClientHello = { ...hello, protocolVersion: PROTOCOL_VERSION };
    client.#server = await client.request<ServerHello>(INITIALIZE, params);
    return client;
  }

  /** What the core agreed to in the handshake. */
  get server(): ServerHello {
    if (!this.#server) throw new RequestFailed({ code: "protocol.not-initialized" });
    return this.#server;
  }

  request<T = unknown>(method: string, params: unknown = null, options: RequestOptions = {}): Promise<T> {
    this.#nextId += 1;
    const id = this.#nextId;
    return new Promise<T>((resolve, reject) => {
      this.#pending.set(id, { resolve: resolve as (value: unknown) => void, reject, options });
      const { signal } = options;
      if (signal) {
        const cancel = () => {
          if (this.#pending.has(id)) void this.#post({ type: "cancel", id }).catch(() => {});
        };
        if (signal.aborted) cancel();
        else signal.addEventListener("abort", cancel, { once: true });
      }
      this.#post({ type: "request", id, method, params }).catch((reason: unknown) => {
        this.#pending.delete(id);
        reject(asFailure(reason));
      });
    });
  }

  notify(method: string, params: unknown = null): Promise<void> {
    return this.#post({ type: "notification", method, params }).catch((reason: unknown) => {
      throw asFailure(reason);
    });
  }

  /** Calls `handler` for every `method` notification until the returned function is called. */
  subscribe(method: string, handler: NotificationHandler): () => void {
    let handlers = this.#subscribers.get(method);
    if (!handlers) {
      handlers = new Set();
      this.#subscribers.set(method, handlers);
    }
    handlers.add(handler);
    return () => {
      handlers.delete(handler);
    };
  }

  /** Fails every waiting request, e.g. when the page reconnects. */
  close(): void {
    for (const pending of this.#pending.values()) {
      pending.reject(new RequestFailed({ code: "protocol.transport.closed" }));
    }
    this.#pending.clear();
  }

  #post(message: Message): Promise<void> {
    return this.#transport.send(JSON.stringify(message));
  }

  #receive(frame: InboundFrame): void {
    if (frame instanceof ArrayBuffer) {
      const bulk = splitBulk(frame);
      if (bulk) this.#pending.get(bulk.id)?.options.onBytes?.(bulk.bytes);
      return;
    }
    switch (frame.type) {
      case "response": {
        const pending = this.#pending.get(frame.id);
        if (!pending) return;
        this.#pending.delete(frame.id);
        if (frame.error) pending.reject(new RequestFailed(frame.error));
        else pending.resolve(frame.result ?? null);
        return;
      }
      case "stream":
        this.#pending.get(frame.id)?.options.onChunk?.(frame.chunk, frame.seq);
        return;
      case "notification":
        for (const handler of this.#subscribers.get(frame.method) ?? []) handler(frame.params);
        return;
      case "request":
        // The front end serves no methods yet.
        void this.#post({
          type: "response",
          id: frame.id,
          error: { code: "protocol.method.not-found", params: { method: frame.method } },
        }).catch(() => {});
        return;
      case "cancel":
        return;
    }
  }
}
