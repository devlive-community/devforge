// Which page of the settings dialog shows what: plugins may have their settings in a group of
// another page. Kept pure so it can be tested without a page.

export interface PagePlace {
  id: string;
  parent: string | null;
  /** The group of the parent that shows the page's settings. */
  group?: string;
  groups?: { id: string; title: string }[];
}

/** The page whose group shows `page`; none when it stands by itself. */
export function hostOf<P extends PagePlace>(pages: readonly P[], page: P): P | undefined {
  if (!page.group) return undefined;
  return pages.find((other) => other.id === page.parent && other.groups?.some((group) => group.id === page.group));
}

/** Where `id` is shown: a page's own id, one shown within another, or `page#group`. */
export function placeOf(pages: readonly PagePlace[], id: string): { page: string; group: string | null } {
  const [page = id, group] = id.split("#");
  const found = pages.find((other) => other.id === page);
  const host = found && hostOf(pages, found);
  if (host) return { page: host.id, group: found.group ?? null };
  return { page, group: group ?? null };
}

/** The pages shown within `page`, in the order of the list. */
export function guestsOf<P extends PagePlace>(pages: readonly P[], page: string): P[] {
  return pages.filter((other) => hostOf(pages, other)?.id === page);
}
