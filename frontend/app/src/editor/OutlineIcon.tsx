import { AtSign, Box, Braces, Component, Database, Hash, ListOrdered, Package, SquareDot, SquareFunction, Tag, Variable, type LucideIcon } from "lucide-react";

/** Icons by the kinds of outline nodes plugins name; anything else gets a hash. */
const ICONS: Record<string, LucideIcon> = {
  element: Tag,
  class: Box,
  interface: Component,
  enum: ListOrdered,
  record: Database,
  annotation: AtSign,
  module: Package,
  package: Package,
  method: SquareFunction,
  function: SquareFunction,
  constructor: SquareFunction,
  field: Variable,
  property: Variable,
  variable: Variable,
  constant: SquareDot,
  initializer: Braces,
};

/** The icon of an outline node of `kind`. */
export function OutlineIcon({ kind, size = 13 }: { kind: string; size?: number }) {
  const Icon = Object.hasOwn(ICONS, kind) ? ICONS[kind]! : Hash;
  return <Icon size={size} aria-hidden="true" />;
}
