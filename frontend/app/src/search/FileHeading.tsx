import { cn } from "@devforge/ui";
import { FileText } from "lucide-react";

import { decorationClass } from "../files/decorationIndex.ts";
import { useDecoration } from "../files/decorations.ts";
import { splitPath } from "./findResults.ts";

/** The heading of a file in a list of places: its name, folder and how many places follow. */
export function FileHeading({ path, relative, count }: { path: string; relative: string; count: number }) {
  const { name, folder } = splitPath(relative);
  const mark = useDecoration(path);
  return (
    <div role="presentation" className="flex h-6 items-center gap-2 px-2 pt-1 text-[12px]">
      <FileText size={13} className="shrink-0 text-fg-muted" />
      <span className={cn("truncate font-medium", decorationClass(mark) || "text-fg")}>{name}</span>
      <span className="min-w-0 flex-1 truncate text-fg-subtle">{folder}</span>
      <span className="shrink-0 text-fg-subtle tabular-nums">{count}</span>
    </div>
  );
}
