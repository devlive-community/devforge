import type { DfpClient } from "@devforge/protocol";

/**
 * Calls `listener` for each `topic` notification of the client `connecting` gives, until the
 * returned function is called. That may be before the client is there: then it never listens.
 */
export function followOn(connecting: Promise<Pick<DfpClient, "subscribe">> | undefined, topic: string, listener: (params: unknown) => void): () => void {
  let live = true;
  let stop: (() => void) | undefined;
  connecting?.then(
    (client) => {
      if (live) stop = client.subscribe(topic, listener);
    },
    () => {},
  );
  return () => {
    live = false;
    stop?.();
  };
}
