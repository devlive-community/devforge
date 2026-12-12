// The status bar's entry for the project's indexes: starts their indexing when the window
// opens, shows how far it is while files wait (what depends on the indexes is incomplete
// then), and pauses or resumes it. Nothing shows once the indexes are complete.

import { Spinner, Tooltip } from "@devforge/ui";
import { CirclePause } from "lucide-react";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";

import { core } from "../dfp.ts";
import { percent, type IndexStatusParams } from "./model.ts";

export function IndexStatus() {
  const { t } = useTranslation();
  const [status, setStatus] = useState<IndexStatusParams | null>(null);

  useEffect(() => {
    let live = true;
    let stop: (() => void) | undefined;
    void core()?.then(async (client) => {
      if (!live) return;
      try {
        const first = await client.request<IndexStatusParams | null>("index/status", {});
        if (!live || !first) return;
        setStatus(first);
        stop = client.subscribe("index/changed", (params) => {
          const next = params as IndexStatusParams;
          if (next.root === first.root) setStatus(next);
        });
      } catch (reason) {
        console.warn("index/status", reason);
      }
    });
    return () => {
      live = false;
      stop?.();
    };
  }, []);

  if (!status || status.state === "ready") return null;
  const paused = status.state === "paused";
  const toggle = () => void core()?.then((client) => client.request(paused ? "index/resume" : "index/pause", {}));
  return (
    <Tooltip content={paused ? t("index.resume") : t("index.pause")} placement="top">
      <button
        type="button"
        onClick={toggle}
        className="flex items-center gap-1 rounded-control px-1.5 py-0.5 text-fg-muted hover:bg-hover hover:text-fg"
      >
        {paused ? <CirclePause size={12} /> : <Spinner className="size-3" />}
        <span className="truncate">{paused ? t("index.paused") : t("index.indexing", { percent: percent(status) })}</span>
      </button>
    </Tooltip>
  );
}
