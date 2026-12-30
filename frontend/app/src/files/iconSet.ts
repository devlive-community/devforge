// Which picture of a set of icons a file or folder has (crates/app/devforge-desktop/src/icon_themes.rs).

export interface IconSet {
  file: string;
  folder: string;
  folderOpen: string | null;
  names: Record<string, string>;
  extensions: Record<string, string>;
  folders: Record<string, string>;
  /** By the kind of symbol; one that is not there keeps the platform's own icon. */
  symbols: Record<string, string>;
  /** The SVG of each icon. */
  pictures: Record<string, string>;
}

const own = (icons: Record<string, string>, key: string) => (Object.hasOwn(icons, key) ? icons[key] : undefined);

/** The name of the icon in `set` for the file or folder called `name`. */
export function iconFor(set: IconSet, name: string, folder: boolean, open: boolean): string {
  const lower = name.toLowerCase();
  if (folder) {
    const special = own(set.folders, lower);
    if (!special) return open ? (set.folderOpen ?? set.folder) : set.folder;
    return open && Object.hasOwn(set.pictures, `${special}-open`) ? `${special}-open` : special;
  }
  const whole = own(set.names, lower);
  if (whole) return whole;
  // The longest ending first: `a.d.ts` before `ts`.
  for (let dot = lower.indexOf("."); dot >= 0; dot = lower.indexOf(".", dot + 1)) {
    const found = own(set.extensions, lower.slice(dot + 1));
    if (found) return found;
  }
  return set.file;
}

/** The name of the icon in `set` for a symbol of `kind`; null: it has none. */
export function symbolIconFor(set: IconSet, kind: string): string | null {
  return own(set.symbols, kind) ?? null;
}
