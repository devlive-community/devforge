// The edition the IDE runs as and how its license can change, as the core reports it.

import { useEffect, useState } from "react";

import { core } from "../dfp.ts";

export type Edition = "community" | "ultimate";

/** A way to activate (or to stop) that the distribution offers. */
export type Step = "account" | "trial" | "key" | "file" | "offline" | "deactivate";

export interface LicenseView {
  edition: Edition;
  licensee: string | null;
  /** Unix milliseconds. */
  expiresMs: number | null;
  /** Empty when nothing can be activated. */
  steps: Step[];
}

/** Runs `method` of the distribution's activation. */
export async function licenseCall<T>(method: string, params: Record<string, unknown> = {}): Promise<T> {
  const client = await core();
  if (!client) throw new Error("no core");
  return client.request<T>("license/call", { method, params });
}

/** The license, kept current. */
export function useLicense(): LicenseView | null {
  const [view, setView] = useState<LicenseView | null>(null);
  useEffect(() => {
    let live = true;
    let stop: (() => void) | undefined;
    void core()?.then((client) => {
      if (!live) return;
      stop = client.subscribe("license/changed", (next) => setView(next as LicenseView));
      client.request<LicenseView>("license/info").then(
        (found) => live && setView(found),
        () => {},
      );
    });
    return () => {
      live = false;
      stop?.();
    };
  }, []);
  return view;
}
