// Which tool window a plugin command opens (see pluginCommands.ts).

/** The tool window of `plugin` a command `<plugin>.<window>.<name>` names, if any. */
export function toolWindowOf(plugin: string, command: string, windows: { id: string; plugin: string }[]): string | null {
  const found = windows.filter((w) => w.plugin === plugin && command.startsWith(`${w.id}.`));
  // The longest id wins: `a.b.c` before `a.b`.
  found.sort((a, b) => b.id.length - a.id.length);
  return found[0]?.id ?? null;
}
