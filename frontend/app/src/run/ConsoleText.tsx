// Console text in its colors, with the files and web addresses it names linked.

import { useEffect, useMemo, type CSSProperties } from "react";

import { PLAIN, parse, type Piece, type Style } from "./ansi.ts";
import { follow, lookUp, useLinks } from "./linkStore.ts";
import { cut, keyOf } from "./links.ts";

const ANSI_NAMES = ["black", "red", "green", "yellow", "blue", "magenta", "cyan", "white"];

function ansiColor(color: number | string): string {
  if (typeof color === "string") return color;
  const name = ANSI_NAMES[color % 8] ?? "white";
  return `var(--df-ansi-${color >= 8 ? "bright-" : ""}${name})`;
}

function css(style: Style): CSSProperties | undefined {
  if (style.fg === null && style.bg === null && !style.bold && !style.dim && !style.italic && !style.underline && !style.inverse) {
    return undefined;
  }
  let fg = style.fg === null ? null : ansiColor(style.fg);
  let bg = style.bg === null ? null : ansiColor(style.bg);
  if (style.inverse) [fg, bg] = [bg ?? "var(--df-bg)", fg ?? "var(--df-fg)"];
  return {
    ...(fg ? { color: fg } : {}),
    ...(bg ? { backgroundColor: bg } : {}),
    ...(style.bold ? { fontWeight: 600 } : {}),
    ...(style.dim ? { opacity: 0.7 } : {}),
    ...(style.italic ? { fontStyle: "italic" } : {}),
    ...(style.underline ? { textDecoration: "underline" } : {}),
  };
}

export function ConsoleText({ pieces }: { pieces: readonly Piece[] }) {
  const find = useLinks((state) => state.find);
  const files = useLinks((state) => state.files);
  const links = useMemo(() => find(pieces), [find, pieces]);
  // Asked again after places were forgotten, which `files` tells.
  useEffect(() => lookUp(links), [links, files]);
  const parts = useMemo(
    () => cut(pieces, links.filter(({ target }) => target.kind === "url" || files[keyOf(target.place)])),
    [pieces, links, files],
  );
  return parts.map(({ text, style, target }, i) =>
    target ? (
      <span
        key={i}
        role="link"
        tabIndex={0}
        style={css(style)}
        className="cursor-pointer text-info underline decoration-dotted underline-offset-2 outline-none hover:decoration-solid focus-visible:ring-2 focus-visible:ring-ring"
        onClick={() => {
          // Selecting the text is not following it.
          if (window.getSelection()?.isCollapsed ?? true) follow(target);
        }}
        onKeyDown={(event) => {
          if (event.key === "Enter") follow(target);
        }}
      >
        {text}
      </span>
    ) : (
      <span key={i} style={css(style)}>
        {text}
      </span>
    ),
  );
}

/** `text` as a program wrote it, line by line, for places that are no console. */
export function ConsoleOutput({ text }: { text: string }) {
  const lines = useMemo(() => {
    let style = PLAIN;
    return text.split("\n").map((line) => {
      const read = parse(line, style);
      style = read.style;
      return read.pieces;
    });
  }, [text]);
  return lines.map((pieces, i) => (
    <div key={i} className="min-h-[1lh]">
      <ConsoleText pieces={pieces} />
    </div>
  ));
}
