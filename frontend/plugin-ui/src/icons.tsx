import {
  AppWindow,
  Braces,
  Bug,
  ClipboardPaste,
  Copy,
  CornerDownRight,
  File,
  FileCode,
  FileCog,
  FileDiff,
  FileImage,
  FileJson,
  FileText,
  Folder,
  FolderInput,
  FolderOpen,
  GitCommitHorizontal,
  History,
  LibraryBig,
  Link2,
  LocateFixed,
  Package,
  PenLine,
  Play,
  Scissors,
  Search,
  ShieldCheck,
  Sparkles,
  SquareSplitHorizontal,
  SquareSplitVertical,
  SquareTerminal,
  Trash2,
  Undo2,
  UserRound,
  WandSparkles,
  X,
  type LucideIcon,
} from "lucide-react";
import { useSyncExternalStore } from "react";

/** Icons an item or an action may name. */
const ICONS: Record<string, LucideIcon> = {
  file: File,
  "file-code": FileCode,
  "file-cog": FileCog,
  "file-image": FileImage,
  "file-json": FileJson,
  "file-text": FileText,
  folder: Folder,
  library: LibraryBig,
  package: Package,
  terminal: SquareTerminal,
  annotate: UserRound,
  close: X,
  compare: FileDiff,
  copy: Copy,
  "copy-path": Link2,
  coverage: ShieldCheck,
  cut: Scissors,
  debug: Bug,
  delete: Trash2,
  format: WandSparkles,
  generate: Braces,
  "git-commit": GitCommitHorizontal,
  "go-to": CornerDownRight,
  history: History,
  locate: LocateFixed,
  move: FolderInput,
  "open-with": AppWindow,
  paste: ClipboardPaste,
  rename: PenLine,
  rollback: Undo2,
  run: Play,
  search: Search,
  sparkles: Sparkles,
  "split-down": SquareSplitVertical,
  "split-right": SquareSplitHorizontal,
};

/** Those that start something look like it wherever they are. */
const STARTS = new Set(["run", "debug", "coverage"]);

/** The pictures of files and folders the user chose, by the file's name; null: the ones above. */
export interface FileIcons {
  subscribe(changed: () => void): () => void;
  /** Changes when the pictures do. */
  version(): number;
  picture(name: string, folder: boolean, open: boolean): string | null;
}

const NONE: FileIcons = { subscribe: () => () => undefined, version: () => 0, picture: () => null };
let source = NONE;

/** Where the pictures come from; set once, before anything is drawn. */
export function setFileIcons(from: FileIcons): void {
  source = from;
}

/** The named icon of an item; an open folder shows open. Unknown names show nothing. `plain`: in
 * the color of the text around it. `file`: the name of the file or folder it stands for, whose own
 * picture shows if there is one; `name` may give it too, after a `#`. */
export function ItemIcon({ name: given, file, open = false, plain = false }: { name: string; file?: string | undefined; open?: boolean; plain?: boolean }) {
  useSyncExternalStore(source.subscribe, source.version);
  const [name = "", made] = given.split("#");
  const of = file ?? made;
  const picture = of ? source.picture(of, name === "folder", open) : null;
  if (picture) return <img aria-hidden alt="" src={picture} width={16} height={16} draggable={false} className="-mx-px shrink-0" />;
  const Icon = name === "folder" && open ? FolderOpen : ICONS[name];
  if (!Icon) return null;
  const color = STARTS.has(name) ? "text-success" : plain ? "" : name === "folder" ? "text-primary" : "text-fg-muted";
  return <Icon aria-hidden size={14} strokeWidth={1.75} className={`shrink-0 ${color}`} />;
}
