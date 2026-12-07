// Typed access to the DevForge Protocol. The message types are generated from the Rust
// definitions; this module adds small helpers on top of them.

export * from "./generated.ts";
export * from "./client.ts";

import type { DfpError, Message, RequestId } from "./generated.ts";

/** Narrows a message to one variant by its `type` tag. */
export type MessageOf<T extends Message["type"]> = Extract<Message, { type: T }>;

export function isResponse(message: Message): message is MessageOf<"response"> {
  return message.type === "response";
}

/** Builds a request message. */
export function request(id: RequestId, method: string, params: unknown = null): MessageOf<"request"> {
  return { type: "request", id, method, params };
}

/** Builds a notification message. */
export function notification(method: string, params: unknown = null): MessageOf<"notification"> {
  return { type: "notification", method, params };
}

/** The error of a failed response, or `undefined` when it succeeded. */
export function responseError(message: MessageOf<"response">): DfpError | undefined {
  return message.error;
}
