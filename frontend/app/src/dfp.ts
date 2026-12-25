// The connection to the core: the DevForge Protocol over a Tauri channel
// (crates/app/devforge-desktop/src/bridge.rs).

import { Channel, invoke, isTauri } from "@tauri-apps/api/core";
import { DfpClient, type InboundFrame, type Transport } from "@devforge/protocol";

import { followOn } from "./follow.ts";
import i18n from "./i18n.ts";

const tauriTransport: Transport = {
  async connect(receive) {
    const channel = new Channel<InboundFrame>();
    channel.onmessage = receive;
    await invoke("dfp_connect", { channel });
  },
  async send(message) {
    await invoke("dfp_send", { message });
  },
};

let connection: Promise<DfpClient> | undefined;

/** The session with the core, started on first use. Undefined outside the desktop shell. */
export function core(): Promise<DfpClient> | undefined {
  if (!isTauri()) return undefined;
  connection ??= DfpClient.connect(tauriTransport, {
    clientName: "devforge-desktop",
    clientVersion: import.meta.env.PACKAGE_VERSION,
    locale: i18n.language,
  });
  return connection;
}

/** Calls `listener` for each `topic` notification of the core until the returned function is called. */
export function follow(topic: string, listener: (params: unknown) => void): () => void {
  return followOn(core(), topic, listener);
}
