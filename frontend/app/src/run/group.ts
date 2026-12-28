// Groups of run configurations: what a group starts, for the title bar's buttons.

/** The core's type that starts other configurations together. */
export const GROUP_TYPE = "org.devlive.devforge.platform/group";

interface Named {
  name: string;
  type: string;
  options: Record<string, unknown>;
}

/** The names of the configurations that start for the one called `name`: its own, or for a
 * group those it names, groups among them opened. */
export function startedBy(name: string, configurations: readonly Named[]): string[] {
  const found = new Set<string>();
  const seen = new Set<string>();
  const open = (next: string) => {
    if (seen.has(next)) return;
    seen.add(next);
    const configuration = configurations.find((c) => c.name === next);
    if (configuration?.type !== GROUP_TYPE) {
      found.add(next);
      return;
    }
    const members = configuration.options.configurations;
    if (Array.isArray(members)) for (const member of members) if (typeof member === "string") open(member);
  };
  open(name);
  return [...found];
}

/** `list` with the entry at `index` moved by `by`. */
export function moved<T>(list: readonly T[], index: number, by: number): T[] {
  const next = [...list];
  const [entry] = next.splice(index, 1);
  if (entry !== undefined) next.splice(index + by, 0, entry);
  return next;
}
