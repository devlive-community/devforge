// The tab of a picture file.

import { Empty, Spinner, cn } from "@devforge/ui";
import { useEffect, useState } from "react";

import { core } from "../dfp.ts";
import type { Tab } from "../editor/layout.ts";
import { errorText } from "../errors.ts";
import { Picture } from "./Picture.tsx";

const sizeOf = (base64: string) => {
  const bytes = (base64.length * 3) / 4;
  return bytes < 1024 * 1024 ? `${Math.max(1, Math.round(bytes / 1024))} KB` : `${(bytes / 1024 / 1024).toFixed(1)} MB`;
};

export function PicturePane({ tab, visible }: { tab: Tab; visible: boolean }) {
  const { path, name } = tab.document;
  const [found, setFound] = useState<{ type: string; data: string } | null>(null);
  const [error, setError] = useState<string | null>(null);

  // Read again whenever it is shown: it may have changed on disk.
  useEffect(() => {
    if (!visible) return;
    let live = true;
    void (async () => {
      try {
        const client = await core();
        const answer = await client?.request<{ type: string; data: string }>("files/image", { path });
        if (live && answer) setFound(answer);
        if (live) setError(null);
      } catch (reason) {
        if (live) setError(errorText(reason));
      }
    })();
    return () => {
      live = false;
    };
  }, [path, visible]);

  return (
    <div className={cn("flex min-h-0 min-w-0 flex-1 flex-col", !visible && "hidden")}>
      {found && !error ? (
        <Picture url={`data:${found.type};base64,${found.data}`} name={name} detail={sizeOf(found.data)} />
      ) : (
        <div className="flex flex-1 items-center justify-center bg-bg">{error ? <Empty title={error} /> : <Spinner />}</div>
      )}
    </div>
  );
}
