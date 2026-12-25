// What a settings page says about a setting that names a program or folder of this computer.

/** What the core answers to `settings/detect`. */
export interface Detected {
  /** What the plugin found, the one it uses by itself first. */
  choices: { value: string; detail: string | null }[];
  /** What the setting's own value comes to, or null when nothing is there. */
  uses: string | null;
  /** Whether the plugin downloads one when none is found. */
  downloads: boolean;
}

export interface PathStatus {
  kind: "looking" | "found" | "none" | "downloads" | "uses" | "missing";
  path: string;
}

/** What to say below the field holding `value`, once `found` is known. */
export function pathStatus(value: string, found: Detected | null): PathStatus {
  if (!found) return { kind: "looking", path: "" };
  if (value.trim()) return found.uses ? { kind: "uses", path: found.uses } : { kind: "missing", path: value };
  const first = found.choices[0];
  if (first) return { kind: "found", path: first.value };
  return { kind: found.downloads ? "downloads" : "none", path: "" };
}
