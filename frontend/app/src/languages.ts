// The languages plugins declare, for places that show or offer them.
import { useEffect, useState } from "react";

import { core } from "./dfp.ts";

export interface DeclaredLanguage {
  id: string;
  /** What the user reads; not translated. */
  name: string;
  /** With their dots, the usual one first. */
  extensions: string[];
}

/** The languages by name, once they are known. */
export function useDeclaredLanguages(): DeclaredLanguage[] | null {
  const [languages, setLanguages] = useState<DeclaredLanguage[] | null>(null);
  useEffect(() => {
    let live = true;
    void (async () => {
      const client = await core();
      const found = await client?.request<{ languages: DeclaredLanguage[] }>("languages/list");
      if (live) setLanguages(found?.languages ?? []);
    })().catch((reason: unknown) => {
      console.warn("languages/list", reason);
      if (live) setLanguages([]);
    });
    return () => {
      live = false;
    };
  }, []);
  return languages;
}
