// The tab of a picture file.

import { Empty, Spinner, cn } from "@devforge/ui";
import { useEffect, useState } from "react";

import { core } from "../dfp.ts";
import type { Tab } from "../editor/layout.ts";
import { errorText } from "../errors.ts";
import { Picture, pictureSize } from "./Picture.tsx";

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
        <Picture url={`data:${found.type};base64,${found.data}`} name={name} detail={pictureSize(found.data)} />
      ) : (
        <div className="flex flex-1 items-center justify-center bg-bg">{error ? <Empty title={error} /> : <Spinner />}</div>
      )}
    </div>
  );
}
