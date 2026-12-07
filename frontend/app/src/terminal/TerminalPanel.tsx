import "@xterm/xterm/css/xterm.css";

import { Button, Empty, IconButton, Spinner, cn } from "@devforge/ui";
import { FitAddon } from "@xterm/addon-fit";
import { Terminal } from "@xterm/xterm";
import { Plus, SquareTerminal, X } from "lucide-react";
import { useEffect, useRef } from "react";
import { useTranslation } from "react-i18next";

import { core } from "../dfp.ts";
import { activateTerminal, closeTerminal, loadTerminals, markExited, newTerminal, terminalCall, useTerminals, type TerminalInfo } from "./store.ts";
import { terminalTheme } from "./theme.ts";

const root = () => getComputedStyle(document.documentElement);

/** One terminal: xterm.js showing the core's output and sending what is typed. */
function TerminalView({ info, visible }: { info: TerminalInfo; visible: boolean }) {
  const { t } = useTranslation();
  const host = useRef<HTMLDivElement>(null);
  const terminal = useRef<Terminal | null>(null);
  const fitNow = useRef<() => void>(() => {});

  useEffect(() => {
    const parent = host.current;
    if (!parent) return;
    const { id } = info;
    const term = new Terminal({
      fontFamily: root().getPropertyValue("--font-mono").trim() || "monospace",
      fontSize: 13,
      lineHeight: 1.2,
      cursorBlink: true,
      scrollback: 10_000,
      theme: terminalTheme(root()),
    });
    const fit = new FitAddon();
    term.loadAddon(fit);
    term.open(parent);
    terminal.current = term;

    // Output: the scrollback, then live output, until the shell ends.
    const abort = new AbortController();
    void core()
      ?.then((client) =>
        client.request<{ exitCode: number | null } | null>("terminal/attach", { id }, { signal: abort.signal, onBytes: (bytes) => term.write(bytes) }),
      )
      .then((done) => {
        const code = done?.exitCode;
        if (abort.signal.aborted || code === null || code === undefined) return;
        term.write(`\r\n\x1b[2m${t("terminal.exited", { code })}\x1b[0m\r\n`);
        markExited(id, code);
      })
      .catch(() => {
        // Closed while reading.
      });
    const typing = term.onData((data) => {
      terminalCall("terminal/write", { id, data }).catch(() => {
        // The shell ended; nothing takes input any more.
      });
    });

    // The pseudo terminal follows the size of the panel.
    let size = { cols: 0, rows: 0 };
    fitNow.current = () => {
      if (parent.offsetWidth === 0 || parent.offsetHeight === 0) return;
      fit.fit();
      if (term.cols === size.cols && term.rows === size.rows) return;
      size = { cols: term.cols, rows: term.rows };
      terminalCall("terminal/resize", { id, ...size }).catch(() => {
        // The shell ended.
      });
    };
    let frame = 0;
    const resized = new ResizeObserver(() => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => fitNow.current());
    });
    resized.observe(parent);

    // The theme follows light and dark.
    const themed = new MutationObserver(() => {
      term.options.theme = terminalTheme(root());
    });
    themed.observe(document.documentElement, { attributes: true, attributeFilter: ["class", "style"] });

    return () => {
      abort.abort();
      cancelAnimationFrame(frame);
      resized.disconnect();
      themed.disconnect();
      typing.dispose();
      term.dispose();
      terminal.current = null;
    };
    // One xterm per terminal; its output arrives through the attach request.
  }, [info.id]);

  useEffect(() => {
    if (!visible) return;
    fitNow.current();
    terminal.current?.focus();
  }, [visible]);

  return <div ref={host} className={cn("min-h-0 min-w-0 flex-1 overflow-hidden py-1 pl-2", !visible && "hidden")} />;
}

/** The window's terminals in tabs. */
export function TerminalPanel() {
  const { t } = useTranslation();
  const { terminals, active, loaded } = useTerminals();

  useEffect(() => {
    void loadTerminals();
  }, []);

  return (
    <div className="flex min-h-0 flex-1 flex-col bg-surface">
      <div role="tablist" aria-label={t("terminal.tabs")} className="flex h-8 shrink-0 items-center gap-0.5 border-b border-border px-1">
        {terminals.map((info, index) => (
          <div
            key={info.id}
            role="tab"
            aria-selected={info.id === active}
            tabIndex={-1}
            onClick={() => activateTerminal(info.id)}
            onAuxClick={(event) => event.button === 1 && closeTerminal(info.id)}
            className={cn(
              "group flex h-6 max-w-48 cursor-default items-center gap-1.5 rounded-control pr-0.5 pl-2 text-[12px]",
              info.id === active ? "bg-active text-fg" : "text-fg-muted hover:bg-hover hover:text-fg",
              info.exitCode !== null && "text-fg-subtle",
            )}
          >
            <SquareTerminal size={13} className="shrink-0" />
            <span className="truncate">{terminals.length > 1 ? `${info.title} (${index + 1})` : info.title}</span>
            <IconButton
              size="sm"
              label={t("terminal.close")}
              noTooltip
              icon={<X size={12} />}
              className="size-5 opacity-0 group-hover:opacity-100 aria-pressed:opacity-100"
              onClick={(event) => {
                event.stopPropagation();
                closeTerminal(info.id);
              }}
            />
          </div>
        ))}
        <IconButton size="sm" label={t("terminal.new")} icon={<Plus size={14} />} onClick={() => void newTerminal()} />
      </div>
      {terminals.length === 0 ? (
        <div className="flex flex-1 items-center justify-center">
          {loaded ? (
            <Empty
              icon={<SquareTerminal size={24} strokeWidth={1.5} />}
              title={t("terminal.none")}
              action={
                <Button size="sm" variant="primary" onClick={() => void newTerminal()}>
                  {t("terminal.new")}
                </Button>
              }
            />
          ) : (
            <Spinner className="size-4" />
          )}
        </div>
      ) : (
        terminals.map((info) => <TerminalView key={info.id} info={info} visible={info.id === active} />)
      )}
    </div>
  );
}
