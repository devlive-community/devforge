// How a setting's JSON Schema becomes a control, and how text a user typed becomes a value.

export type Control =
  | { kind: "switch" }
  /** The color theme: the platform's and those plugins contribute. */
  | { kind: "theme" }
  /** The icons of files: sets that plugins contribute. */
  | { kind: "iconTheme" }
  | { kind: "keymap" }
  /** The interface language: the system's or one a language pack provides. */
  | { kind: "language" }
  /** An address and a button that checks the network settings reach it. */
  | { kind: "networkCheck" }
  /** Sharing usage statistics, with a way to see what would be sent. */
  | { kind: "telemetryUsage" }
  /** The update channel, with what the updater is doing beside it. */
  | { kind: "updateChannel"; options: { value: string; title: string | null }[] }
  /** Which provider answers each capability of each language. */
  | { kind: "capabilityRoutes" }
  /** The provider, model and effort of each AI role. */
  | { kind: "aiRoles" }
  /** The user's own live templates. */
  | { kind: "liveTemplates" }
  | { kind: "agentHooks" }
  | { kind: "contextSizes" }
  | { kind: "modelPrices" }
  /** Which tool windows have a button. */
  | { kind: "toolWindowButtons" }
  /** Kinds of new files: those a plugin comes with, and the user's own. */
  | { kind: "fileTemplates"; builtIn: OwnFileTemplate[] }
  /** How files are opened by their endings. */
  | { kind: "fileTypes" }
  /** Where the previews of files are shown, by their endings. */
  | { kind: "previews" }
  /** The project's folder that is the agent's. */
  | { kind: "agentFolder" }
  | { kind: "personalFolder" }
  /** The skills, agents and the like; it holds no value. */
  | { kind: "agentExtras" }
  | { kind: "select"; options: { value: string; title: string | null }[] }
  | { kind: "number"; integer: boolean; minimum: number | null; maximum: number | null }
  | { kind: "text" }
  /** A program or a folder of this computer, which the plugin may find by itself. */
  | { kind: "path"; want: "file" | "directory"; detects: boolean }
  | { kind: "list" }
  | { kind: "json" };

export type Schema = Record<string, unknown>;

function types(schema: Schema): string[] {
  const type = schema.type;
  if (typeof type === "string") return [type];
  if (Array.isArray(type)) return type.filter((t): t is string => typeof t === "string");
  return [];
}

/** The control for a schema; anything unusual is edited as JSON. */
export function controlFor(schema: Schema): Control {
  if (schema["x-control"] === "theme") return { kind: "theme" };
  if (schema["x-control"] === "iconTheme") return { kind: "iconTheme" };
  if (schema["x-control"] === "keymap") return { kind: "keymap" };
  if (schema["x-control"] === "language") return { kind: "language" };
  if (schema["x-control"] === "networkCheck") return { kind: "networkCheck" };
  if (schema["x-control"] === "capabilityRoutes") return { kind: "capabilityRoutes" };
  if (schema["x-control"] === "aiRoles") return { kind: "aiRoles" };
  if (schema["x-control"] === "liveTemplates") return { kind: "liveTemplates" };
  if (schema["x-control"] === "agentHooks") return { kind: "agentHooks" };
  if (schema["x-control"] === "contextSizes") return { kind: "contextSizes" };
  if (schema["x-control"] === "modelPrices") return { kind: "modelPrices" };
  if (schema["x-control"] === "fileTemplates") return { kind: "fileTemplates", builtIn: fileTemplatesOf(schema["x-templates"]) };
  if (schema["x-control"] === "fileTypes") return { kind: "fileTypes" };
  if (schema["x-control"] === "previews") return { kind: "previews" };
  if (schema["x-control"] === "toolWindowButtons") return { kind: "toolWindowButtons" };
  if (schema["x-control"] === "agentFolder") return { kind: "agentFolder" };
  if (schema["x-control"] === "agentExtras") return { kind: "agentExtras" };
  if (schema["x-control"] === "personalFolder") return { kind: "personalFolder" };
  if (schema["x-control"] === "telemetryUsage") return { kind: "telemetryUsage" };
  if (schema["x-control"] === "updateChannel") {
    const select = controlFor({ ...schema, "x-control": undefined });
    return { kind: "updateChannel", options: select.kind === "select" ? select.options : [] };
  }
  if (Array.isArray(schema.enum) && schema.enum.every((v) => typeof v === "string")) {
    const titles = Array.isArray(schema["x-enumTitles"]) ? (schema["x-enumTitles"] as unknown[]) : [];
    return {
      kind: "select",
      options: (schema.enum as string[]).map((value, i) => ({
        value,
        title: typeof titles[i] === "string" ? (titles[i] as string) : null,
      })),
    };
  }
  const [type, ...others] = types(schema).filter((t) => t !== "null");
  if (others.length > 0) return { kind: "json" };
  switch (type) {
    case "boolean":
      return { kind: "switch" };
    case "integer":
    case "number":
      return {
        kind: "number",
        integer: type === "integer",
        minimum: typeof schema.minimum === "number" ? schema.minimum : null,
        maximum: typeof schema.maximum === "number" ? schema.maximum : null,
      };
    case "string": {
      const want = schema["x-choices"];
      if (want !== "file" && want !== "directory") return { kind: "text" };
      return { kind: "path", want, detects: typeof schema["x-detect"] === "string" };
    }
    case "array": {
      const items = schema.items as Schema | undefined;
      return items && types(items).includes("string") ? { kind: "list" } : { kind: "json" };
    }
    default:
      return { kind: "json" };
  }
}

/** The text a control shows for `value`. */
export function textOf(control: Control, value: unknown): string {
  if (control.kind === "list") return Array.isArray(value) ? value.join("\n") : "";
  if (control.kind === "json") return JSON.stringify(value ?? null, null, 2);
  return value === null || value === undefined ? "" : String(value);
}

/** The value typed text stands for, or `undefined` if it is not one. */
export function parseText(control: Control, text: string): unknown {
  switch (control.kind) {
    case "number": {
      const trimmed = text.trim();
      if (!/^-?\d+(\.\d+)?$/.test(trimmed)) return undefined;
      const value = Number(trimmed);
      if (control.integer && !Number.isInteger(value)) return undefined;
      return value;
    }
    case "list":
      return text
        .split("\n")
        .map((line) => line.trim())
        .filter(Boolean);
    case "json":
      try {
        return JSON.parse(text) as unknown;
      } catch {
        return undefined;
      }
    default:
      return text;
  }
}

/** Routes `value` with `choice` for `language`'s `capability`; `auto` drops the entry. */
export function withChoice(value: unknown, language: string, capability: string, choice: string): Record<string, Record<string, string>> {
  const routes: Record<string, Record<string, string>> = {};
  if (value && typeof value === "object") {
    for (const [lang, choices] of Object.entries(value as Record<string, unknown>)) {
      if (choices && typeof choices === "object") routes[lang] = { ...(choices as Record<string, string>) };
    }
  }
  const choices = { ...routes[language] };
  if (choice === "auto") delete choices[capability];
  else choices[capability] = choice;
  if (Object.keys(choices).length === 0) delete routes[language];
  else routes[language] = choices;
  return routes;
}

export interface AiRoute {
  provider: string;
  model: string;
  effort?: string;
}

/** The AI roles setting `value` with `role` going to `route`, or to nothing. */
export function withRole(value: unknown, role: string, route: AiRoute | null): Record<string, AiRoute> {
  const roles: Record<string, AiRoute> = {};
  if (value && typeof value === "object") {
    for (const [name, chosen] of Object.entries(value as Record<string, unknown>)) {
      const r = chosen as Partial<AiRoute> | null;
      if (r && typeof r.provider === "string" && typeof r.model === "string") roles[name] = { ...(r as AiRoute) };
    }
  }
  if (route) roles[role] = route.effort ? route : { provider: route.provider, model: route.model };
  else delete roles[role];
  return roles;
}

/** A live template of the user's own, as the setting `templates.custom` keeps it. */
export interface CustomTemplate {
  abbreviation: string;
  description?: string;
  body: string;
  extensions: string[];
}

/** The templates in the setting's `value`; what is not one is left out. */
export function templatesOf(value: unknown): CustomTemplate[] {
  if (!Array.isArray(value)) return [];
  return value.filter((one: unknown): one is CustomTemplate => {
    const t = one as Partial<CustomTemplate> | null;
    return typeof t?.abbreviation === "string" && typeof t.body === "string" && Array.isArray(t.extensions);
  });
}

/** A command run while the agent works: after it changed files, or once it is done. */
/** The least tokens of context the agent works with (`LEAST_CONTEXT` in ai_egress.rs). */
export const LEAST_CONTEXT = 16_000;

/** The contexts chosen for models, by `<provider> <model>`. */
export function contextSizesOf(value: unknown): Record<string, number> {
  if (!value || typeof value !== "object" || Array.isArray(value)) return {};
  return Object.fromEntries(Object.entries(value).filter((entry): entry is [string, number] => typeof entry[1] === "number"));
}

/** The tokens typed as `200000`, `200k` or `1m`; none when it is no such number or too few. */
export function tokensOf(text: string): number | null {
  const [, digits, unit] = /^([\d.]+)\s*([km]?)$/i.exec(text.trim().replace(/[,_]/g, "")) ?? [];
  const tokens = Math.round(Number(digits) * ({ k: 1_000, m: 1_000_000 }[unit?.toLowerCase() ?? ""] ?? 1));
  return tokens >= LEAST_CONTEXT ? tokens : null;
}

export interface AgentHook {
  when: "start" | "prompt" | "before" | "changed" | "compact" | "done";
  command: string;
  /** Patterns of the files it is for, separated by spaces; all when empty. */
  files: string;
  /** The tools one that runs before them looks at; all that do more than read when empty. */
  tools?: string;
}

/** In the order a session comes to them. */
export const HOOK_TIMES = ["start", "prompt", "before", "changed", "compact", "done"] as const;

/** Whether one that runs at `when` is for certain files. */
export function hookHasFiles(when: AgentHook["when"]): boolean {
  return when === "before" || when === "changed" || when === "done";
}

export function agentHooksOf(value: unknown): AgentHook[] {
  if (!Array.isArray(value)) return [];
  return value.flatMap((one: unknown): AgentHook[] => {
    const hook = one as Partial<AgentHook> | null;
    if (typeof hook?.command !== "string" || !HOOK_TIMES.includes(hook.when as AgentHook["when"])) return [];
    const when = hook.when as AgentHook["when"];
    return [{ when, command: hook.command, files: hook.files ?? "", ...(when === "before" ? { tools: hook.tools ?? "" } : {}) }];
  });
}

/** File name endings typed as `.java, kt`, each with its dot. */
export function extensionsOf(text: string): string[] {
  const found = text.split(/[\s,;]+/).filter(Boolean);
  return [...new Set(found.map((one) => (one.startsWith(".") ? one : `.${one.replace(/^\*\.?/, "")}`)))].filter((one) => one.length > 1);
}

export type TemplateProblem = "abbreviation" | "duplicate" | "extensions" | "body" | "fields";

/** What keeps `template` from working next to `others`, or null; the core reads it the same way. */
export function templateProblem(template: CustomTemplate, others: CustomTemplate[]): TemplateProblem | null {
  if (!/^[\p{Alphabetic}\p{N}_]+$/u.test(template.abbreviation)) return "abbreviation";
  const shares = (other: CustomTemplate) => other.extensions.some((e) => template.extensions.includes(e));
  if (others.some((other) => other.abbreviation === template.abbreviation && shares(other))) return "duplicate";
  if (template.extensions.length === 0) return "extensions";
  if (!template.body.trim()) return "body";
  // Every other piece between dollars is a field's name; none is a dollar itself.
  const pieces = template.body.split("$");
  const names = pieces.filter((_, index) => index % 2 === 1);
  if (pieces.length % 2 === 0 || names.some((name) => !/^[\p{Alphabetic}\p{N}_]*$/u.test(name))) return "fields";
  return null;
}

/** A kind of new file: the user's own, or one a plugin comes with. */
export interface OwnFileTemplate {
  /** Which one of the plugin's it is; none for the user's own. */
  id?: string;
  title: string;
  /** The file's name; `$NAME$` in it is asked for. */
  file: string;
  body: string;
}

export function fileTemplatesOf(value: unknown): OwnFileTemplate[] {
  if (!Array.isArray(value)) return [];
  return value.filter((one: unknown): one is OwnFileTemplate => {
    const t = one as Partial<OwnFileTemplate> | null;
    return typeof t?.title === "string" && typeof t.file === "string" && typeof t.body === "string";
  });
}

/** Whose messages the texts of a setting of `plugin` are: some the platform gives its page. */
export function speakerOf(plugin: string, schema: Schema): string {
  return schema["x-platform"] === true ? "org.devlive.devforge.platform" : plugin;
}

const idOf = (one: unknown) => (one as { id?: unknown } | null)?.id;

/**
 * The kinds of files there are: those the plugin comes with (`builtIn`), as `value` changes them
 * or without those it takes away, then the user's own. As `templates` in file_templates.rs.
 */
export function fileTemplatesIn(builtIn: OwnFileTemplate[], value: unknown): OwnFileTemplate[] {
  const entries: unknown[] = Array.isArray(value) ? value : [];
  const own = fileTemplatesOf(entries).filter((one) => one.id === undefined);
  const came = builtIn.flatMap((one) => {
    const change = entries.find((entry) => idOf(entry) === one.id);
    if ((change as { removed?: unknown } | undefined)?.removed === true) return [];
    return [fileTemplatesOf([change])[0] ?? one];
  });
  return [...came, ...own];
}

/**
 * `value` with the kind of file at `index` of {@link fileTemplatesIn} changed to `next`, or
 * taken away (`null`); past the last one is a new one. Only what differs from the plugin's is
 * kept, so that what it brings later is there too.
 */
export function withFileTemplate(builtIn: OwnFileTemplate[], value: unknown, index: number, next: OwnFileTemplate | null): unknown[] {
  const entries: unknown[] = Array.isArray(value) ? value : [];
  const all = fileTemplatesIn(builtIn, value);
  const id = all[index]?.id;
  if (id !== undefined) {
    const others = entries.filter((entry) => idOf(entry) !== id);
    if (next === null) return [...others, { id, removed: true }];
    const came = builtIn.find((one) => one.id === id);
    const same = came?.title === next.title && came.file === next.file && came.body === next.body;
    return same ? others : [...others, { ...next, id }];
  }
  const changes = entries.filter((entry) => idOf(entry) !== undefined);
  const own = all.filter((one) => one.id === undefined);
  own.splice(index - (all.length - own.length), 1, ...(next ? [next] : []));
  return [...changes, ...own];
}

/** What keeps `template` from being used, as `is_file_name` in file_templates.rs says. */
export function fileTemplateProblem(template: OwnFileTemplate): "title" | "file" | null {
  if (!template.title.trim()) return "title";
  const { file } = template;
  if (!file.trim() || /[/\\]/.test(file) || file === "." || file === ".." || file.replace("$NAME$", "").includes("$")) return "file";
  return null;
}
