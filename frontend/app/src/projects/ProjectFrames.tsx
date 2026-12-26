import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { isTauri } from "@tauri-apps/api/core";

import { boot } from "../boot.ts";
import { PAGE_PARAMETER, host, shellTransport } from "../shell.ts";
import { useWindowProjects, type ProjectPage } from "./store.ts";

/** Above everything of this page, its dialogs too: another project's page covers it whole. */
const OVER_ALL = 100_000;

const waiting = new Map<string, () => void>();

/** Puts in place what the pages in frames reach the shell through. */
function beHost(): void {
  window.__DEVFORGE_HOST__ ??= {
    boot(label) {
      const page = useWindowProjects.getState().pages.find((one) => one.label === label);
      if (!page) return undefined;
      const { colors: _, ...own } = boot();
      // As this page looks now: the theme may have changed since the window opened.
      const dark = document.documentElement.classList.contains("dark");
      const colors = Object.fromEntries(
        [...document.documentElement.style].filter((name) => name.startsWith("--df-")).map((name) => [name.slice(5), document.documentElement.style.getPropertyValue(name)]),
      );
      return { ...own, theme: dark ? "dark" : "light", colors, view: { kind: "project", project: page.project } };
    },
    transport: shellTransport,
    inShell: isTauri,
    shellWindow: getCurrentWindow,
    ready: (label) => waiting.get(label)?.(),
  };
}

function Frame({ page, active }: { page: ProjectPage; active: boolean }) {
  const frame = useRef<HTMLIFrameElement>(null);
  const [ready, setReady] = useState(false);
  useEffect(() => {
    waiting.set(page.label, () => setReady(true));
    return () => void waiting.delete(page.label);
  }, [page.label]);
  const shown = active && ready;
  useEffect(() => {
    if (shown) frame.current?.contentWindow?.focus();
  }, [shown]);
  return (
    <iframe
      ref={frame}
      title={page.project.name}
      src={`/?${PAGE_PARAMETER}=${encodeURIComponent(page.label)}`}
      allow="clipboard-read; clipboard-write"
      // Kept laid out while hidden, so that editors and terminals keep their size.
      className="absolute inset-0 h-full w-full border-0 bg-bg"
      style={{ visibility: shown ? "visible" : "hidden" }}
    />
  );
}

/** The pages of the other projects of the window, over the one of its main project. */
export function ProjectFrames() {
  const { pages, active } = useWindowProjects();
  const others = host ? [] : pages.filter((page) => !page.main);
  const over = others.some((page) => page.label === active);
  useEffect(() => {
    if (host || others.length === 0) return;
    if (!over) window.focus();
  }, [over, others.length]);
  if (others.length === 0) return null;
  beHost();
  return createPortal(
    <div className="fixed inset-0" style={{ zIndex: OVER_ALL, pointerEvents: over ? undefined : "none", visibility: over ? undefined : "hidden" }}>
      {others.map((page) => (
        <Frame key={page.label} page={page} active={page.label === active} />
      ))}
    </div>,
    document.body,
  );
}
