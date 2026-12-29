import {
  File,
  FileCode,
  FileCog,
  FileImage,
  FileJson,
  FileText,
  Folder,
  FolderOpen,
  Package,
  SquareTerminal,
  type LucideIcon,
} from "lucide-react";

/** Icons an item may name. Plugin-supplied images arrive with plugin resources. */
const ICONS: Record<string, LucideIcon> = {
  file: File,
  "file-code": FileCode,
  "file-cog": FileCog,
  "file-image": FileImage,
  "file-json": FileJson,
  "file-text": FileText,
  folder: Folder,
  package: Package,
  terminal: SquareTerminal,
};

/** The named icon of an item; an open folder shows open. Unknown names show nothing. `plain`: in
 * the color of the text around it. */
export function ItemIcon({ name, open = false, plain = false }: { name: string; open?: boolean; plain?: boolean }) {
  const Icon = name === "folder" && open ? FolderOpen : ICONS[name];
  if (!Icon) return null;
  return <Icon aria-hidden size={14} strokeWidth={1.75} className={plain ? "shrink-0" : name === "folder" ? "shrink-0 text-primary" : "shrink-0 text-fg-muted"} />;
}
