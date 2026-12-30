import { symbolLook, symbolParts } from "@devforge/editor";
import { createElement } from "react";

/** The icon of a symbol of `kind`, as in completion lists. */
export function OutlineIcon({ kind, size = 15 }: { kind: string; size?: number }) {
  const look = symbolLook(kind);
  const { box, parts } = symbolParts(look);
  return (
    <svg viewBox={box} width={size} height={size} style={{ color: look.color }} aria-hidden="true">
      {parts.map(({ tag, attributes, text }, index) => createElement(tag, { key: index, ...attributes }, text))}
    </svg>
  );
}
