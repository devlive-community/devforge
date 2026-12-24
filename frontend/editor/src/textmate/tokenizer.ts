// A TextMate grammar tokenizer.
//
// Grammars are the JSON form of TextMate language definitions: `match` rules, `begin`/`end`
// and `begin`/`while` regions with captures, nested `patterns`, a `repository` and includes
// (`#name`, `$self`, `$base`, `source.other`, `source.other#name`). Patterns use Oniguruma
// syntax and are converted to JavaScript regular expressions. A line is tokenized with the
// state the previous line ended in; states are immutable, so callers cache one per line and
// restart anywhere.
//
// Not supported yet: injections and `patterns` inside captures (the capture keeps its scope).

import { toRegExp } from "oniguruma-to-es";

export interface RawCapture {
  name?: string;
  patterns?: RawRule[];
}

export type RawCaptures = Record<string, RawCapture>;

export interface RawRule {
  include?: string;
  match?: string;
  begin?: string;
  end?: string;
  while?: string;
  name?: string;
  contentName?: string;
  captures?: RawCaptures;
  beginCaptures?: RawCaptures;
  endCaptures?: RawCaptures;
  whileCaptures?: RawCaptures;
  patterns?: RawRule[];
  repository?: Record<string, RawRule>;
  applyEndPatternLast?: boolean | number;
  disabled?: boolean | number;
}

export interface RawGrammar {
  scopeName: string;
  patterns: RawRule[];
  repository?: Record<string, RawRule>;
}

export interface Token {
  start: number;
  end: number;
  /** Outermost first. */
  scopes: readonly string[];
}

interface Captures {
  [group: number]: string | undefined;
}

interface MatchRule {
  kind: "match";
  id: number;
  regex: RegExp;
  name: string | undefined;
  captures: Captures;
}

interface RegionRule {
  kind: "region";
  id: number;
  begin: RegExp;
  /** The end (or while) pattern; may refer back to groups of the begin match. */
  closeSource: string;
  closeIsWhile: boolean;
  name: string | undefined;
  contentName: string | undefined;
  beginCaptures: Captures;
  closeCaptures: Captures;
  endLast: boolean;
  /** Resolved on first use, since regions may include themselves. */
  patterns: () => Rule[];
}

type Rule = MatchRule | RegionRule;

/** Where includes in a rule resolve. */
interface Scope {
  grammar: CompiledGrammar;
  base: CompiledGrammar;
  /** Repositories from the innermost rule out to the grammar's. */
  repositories: readonly Record<string, RawRule>[];
}

interface CompiledGrammar {
  raw: RawGrammar;
  /** Top-level rules, by the base grammar they were resolved for. */
  roots: Map<CompiledGrammar, Rule[]>;
}

class Frame {
  readonly rule: RegionRule | null;
  /** The compiled end or while pattern. */
  readonly close: RegExp | null;
  /** Scopes of the region's delimiters. */
  readonly scopes: readonly string[];
  /** Scopes inside the region. */
  readonly content: readonly string[];
  readonly patterns: Rule[];
  readonly parent: Frame | null;

  constructor(
    rule: RegionRule | null,
    close: RegExp | null,
    scopes: readonly string[],
    content: readonly string[],
    patterns: Rule[],
    parent: Frame | null,
  ) {
    this.rule = rule;
    this.close = close;
    this.scopes = scopes;
    this.content = content;
    this.patterns = patterns;
    this.parent = parent;
  }
}

/** Where a line ends: the open regions. Immutable; compare with `sameState`. */
export class LineState {
  readonly frame: Frame;

  constructor(frame: Frame) {
    this.frame = frame;
  }
}

export function sameState(a: LineState, b: LineState): boolean {
  let x: Frame | null = a.frame;
  let y: Frame | null = b.frame;
  while (x && y) {
    if (x === y) return true;
    if (x.rule !== y.rule || x.close?.source !== y.close?.source || x.content.join(" ") !== y.content.join(" ")) {
      return false;
    }
    x = x.parent;
    y = y.parent;
  }
  return x === y;
}

/** Most matches tried on one line before the rest is left unscoped. */
const MAX_STEPS = 4000;

export class Registry {
  readonly #grammars = new Map<string, CompiledGrammar>();
  readonly #regexes = new Map<string, RegExp | null>();
  #nextId = 0;
  readonly #onError: (pattern: string, reason: unknown) => void;

  constructor(onError: (pattern: string, reason: unknown) => void = () => {}) {
    this.#onError = onError;
  }

  add(raw: RawGrammar): void {
    this.#grammars.set(raw.scopeName, { raw, roots: new Map() });
  }

  has(scopeName: string): boolean {
    return this.#grammars.has(scopeName);
  }

  /** Scope names `raw` includes from other grammars. */
  static dependencies(raw: RawGrammar): string[] {
    const found = new Set<string>();
    const visit = (rule: RawRule | undefined) => {
      if (!rule) return;
      const include = rule.include;
      if (include && !include.startsWith("#") && !include.startsWith("$")) {
        found.add(include.split("#")[0] as string);
      }
      rule.patterns?.forEach(visit);
      Object.values(rule.repository ?? {}).forEach(visit);
      for (const captures of [rule.captures, rule.beginCaptures, rule.endCaptures, rule.whileCaptures]) {
        Object.values(captures ?? {}).forEach((capture) => capture.patterns?.forEach(visit));
      }
    };
    raw.patterns.forEach(visit);
    Object.values(raw.repository ?? {}).forEach(visit);
    found.delete(raw.scopeName);
    return [...found];
  }

  /** The state a document in `scopeName` starts in, or `null` if the grammar is unknown. */
  initial(scopeName: string): LineState | null {
    const grammar = this.#grammars.get(scopeName);
    if (!grammar) return null;
    const root = this.#root(grammar, grammar);
    return new LineState(new Frame(null, null, [scopeName], [scopeName], root, null));
  }

  /** Roots being built: a top-level include of one of them would never end. */
  readonly #building = new Set<string>();

  #root(grammar: CompiledGrammar, base: CompiledGrammar): Rule[] {
    const cached = grammar.roots.get(base);
    if (cached) return cached;
    const key = `${grammar.raw.scopeName} ${base.raw.scopeName}`;
    if (this.#building.has(key)) return [];
    this.#building.add(key);
    const scope: Scope = { grammar, base, repositories: [grammar.raw.repository ?? {}] };
    const root = this.#flatten(grammar.raw.patterns, scope, new Set());
    this.#building.delete(key);
    grammar.roots.set(base, root);
    return root;
  }

  #regex(source: string): RegExp | null {
    if (this.#regexes.has(source)) return this.#regexes.get(source) ?? null;
    let regex: RegExp | null = null;
    try {
      regex = toRegExp(source, { global: true, hasIndices: true, rules: { allowOrphanBackrefs: true } });
    } catch (reason) {
      this.#onError(source, reason);
    }
    this.#regexes.set(source, regex);
    return regex;
  }

  #captures(raw: RawCaptures | undefined): Captures {
    const out: Captures = {};
    for (const [group, capture] of Object.entries(raw ?? {})) out[Number(group)] = capture.name;
    return out;
  }

  /** Rules for a list of raw rules, includes resolved and containers flattened. */
  #flatten(raws: RawRule[] | undefined, scope: Scope, seen: Set<RawRule>): Rule[] {
    const out: Rule[] = [];
    for (const raw of raws ?? []) {
      if (raw.disabled) continue;
      if (raw.include !== undefined) {
        const target = this.#resolveInclude(raw.include, scope);
        if (!target) continue;
        // Containers guard themselves against cycles; regions resolve their patterns lazily.
        if (target.kind === "rules") out.push(...target.rules);
        else out.push(...this.#flatten([target.raw], target.scope, seen));
        continue;
      }
      const rule = this.#rule(raw, scope, seen);
      if (rule === "container") {
        if (seen.has(raw)) continue;
        seen.add(raw);
        out.push(...this.#flatten(raw.patterns, this.#inner(raw, scope), seen));
        seen.delete(raw);
      } else if (rule) {
        out.push(rule);
      }
    }
    return out;
  }

  #inner(raw: RawRule, scope: Scope): Scope {
    return raw.repository ? { ...scope, repositories: [raw.repository, ...scope.repositories] } : scope;
  }

  #resolveInclude(
    include: string,
    scope: Scope,
  ): { kind: "raw"; raw: RawRule; scope: Scope } | { kind: "rules"; rules: Rule[] } | null {
    if (include === "$self") return { kind: "rules", rules: this.#root(scope.grammar, scope.base) };
    if (include === "$base") return { kind: "rules", rules: this.#root(scope.base, scope.base) };
    if (include.startsWith("#")) {
      const name = include.slice(1);
      for (const repository of scope.repositories) {
        const raw = repository[name];
        if (raw) return { kind: "raw", raw, scope };
      }
      return null;
    }
    const [scopeName, name] = include.split("#") as [string, string | undefined];
    const grammar = this.#grammars.get(scopeName);
    if (!grammar) return null;
    if (name === undefined) return { kind: "rules", rules: this.#root(grammar, scope.base) };
    const raw = grammar.raw.repository?.[name];
    if (!raw) return null;
    return { kind: "raw", raw, scope: { grammar, base: scope.base, repositories: [grammar.raw.repository ?? {}] } };
  }

  #compiled = new WeakMap<RawRule, Rule | null>();

  #rule(raw: RawRule, scope: Scope, seen: Set<RawRule>): Rule | "container" | null {
    if (raw.match === undefined && raw.begin === undefined) return "container";
    const cached = this.#compiled.get(raw);
    if (cached !== undefined) return cached;
    let rule: Rule | null = null;
    if (raw.match !== undefined) {
      const regex = this.#regex(raw.match);
      if (regex) {
        rule = { kind: "match", id: ++this.#nextId, regex, name: raw.name, captures: this.#captures(raw.captures) };
      }
    } else if (raw.begin !== undefined && (raw.end !== undefined || raw.while !== undefined)) {
      const begin = this.#regex(raw.begin);
      if (begin) {
        const inner = this.#inner(raw, scope);
        let patterns: Rule[] | undefined;
        const isWhile = raw.while !== undefined;
        rule = {
          kind: "region",
          id: ++this.#nextId,
          begin,
          closeSource: (isWhile ? raw.while : raw.end) as string,
          closeIsWhile: isWhile,
          name: raw.name,
          contentName: raw.contentName,
          beginCaptures: this.#captures(raw.beginCaptures ?? raw.captures),
          closeCaptures: this.#captures((isWhile ? raw.whileCaptures : raw.endCaptures) ?? raw.captures),
          endLast: Boolean(raw.applyEndPatternLast),
          patterns: () => (patterns ??= this.#flatten(raw.patterns, inner, new Set(seen))),
        };
      }
    }
    this.#compiled.set(raw, rule);
    return rule;
  }

  /** The end or while pattern of a region opened by `match`, back references filled in. */
  #close(rule: RegionRule, match: RegExpExecArray): RegExp | null {
    const source = rule.closeSource.replace(/\\(\d)/g, (whole, digit: string) => {
      const text = match[Number(digit)];
      return text === undefined ? whole : text.replace(/[.*+?^${}()|[\]\\\-/]/g, "\\$&");
    });
    return this.#regex(source);
  }

  /** Tokens of `line` (without its line break) and the state it ends in. */
  tokenizeLine(line: string, state: LineState): { tokens: Token[]; state: LineState } {
    const text = `${line}\n`;
    const tokens: Token[] = [];
    let frame = state.frame;
    let pos = 0;

    const emit = (start: number, end: number, scopes: readonly string[]) => {
      const clipped = Math.min(end, line.length);
      if (clipped <= start) return;
      const last = tokens[tokens.length - 1];
      if (last && last.end === start && last.scopes === scopes) last.end = clipped;
      else tokens.push({ start, end: clipped, scopes });
    };

    const emitMatch = (match: RegExpExecArray, scopes: readonly string[], captures: Captures) => {
      const start = match.index;
      const end = start + match[0].length;
      const indices = match.indices;
      // Positions where the scopes change, with the scopes from there on.
      const marks: { at: number; scopes: readonly string[] }[] = [];
      const covering: { from: number; to: number; name: string }[] = [];
      for (const [group, name] of Object.entries(captures)) {
        if (!name) continue;
        const span = indices?.[Number(group)];
        if (!span || span[0] === span[1]) continue;
        covering.push({ from: span[0], to: span[1], name });
      }
      if (covering.length === 0) {
        emit(start, end, scopes);
        return;
      }
      const points = new Set<number>([start, end]);
      for (const c of covering) {
        points.add(c.from);
        points.add(c.to);
      }
      const sorted = [...points].filter((p) => p >= start && p <= end).sort((a, b) => a - b);
      for (let i = 0; i + 1 < sorted.length; i += 1) {
        const from = sorted[i] as number;
        const names = covering.filter((c) => c.from <= from && c.to > from).map((c) => c.name);
        marks.push({ at: from, scopes: names.length ? [...scopes, ...names.flatMap(split)] : scopes });
      }
      for (let i = 0; i < marks.length; i += 1) {
        const mark = marks[i] as { at: number; scopes: readonly string[] };
        emit(mark.at, sorted[i + 1] as number, mark.scopes);
      }
    };

    // Regions opened with `while` continue only while their pattern matches at the line start.
    if (pos === 0) {
      const chain: Frame[] = [];
      for (let f: Frame | null = frame; f; f = f.parent) chain.unshift(f);
      for (const f of chain) {
        if (!f.rule?.closeIsWhile || !f.close) continue;
        f.close.lastIndex = pos;
        const match = f.close.exec(text);
        if (!match || match.index !== pos) {
          frame = f.parent ?? frame;
          break;
        }
        emitMatch(match, f.scopes, f.rule.closeCaptures);
        pos = match.index + match[0].length;
      }
    }

    // A search result stays good while it lies at or after the current position, so each
    // pattern runs again only when the position passed its last match (or it found none
    // from an earlier position). Patterns anchored to the search start (\G) always run.
    const searched = new Map<RegExp, { from: number; match: RegExpExecArray | null }>();
    const search = (regex: RegExp): RegExpExecArray | null => {
      if (!regex.sticky) {
        const known = searched.get(regex);
        if (known && known.from <= pos && (known.match === null || known.match.index >= pos)) return known.match;
      }
      regex.lastIndex = pos;
      const match = regex.exec(text);
      if (!regex.sticky) searched.set(regex, { from: pos, match });
      return match;
    };

    // Where the regions opened on this line began, before what opened them.
    const began = new Map<Frame, number>();
    for (let step = 0; step < MAX_STEPS && pos < text.length; step += 1) {
      const rules = frame.patterns;
      let best: { match: RegExpExecArray; rule: Rule | null } | null = null;
      const consider = (regex: RegExp, rule: Rule | null) => {
        const match = search(regex);
        if (match && (!best || match.index < best.match.index)) best = { match, rule };
      };
      const close = frame.rule && !frame.rule.closeIsWhile ? frame.close : null;
      if (close && !frame.rule?.endLast) consider(close, null);
      for (const rule of rules) {
        consider(rule.kind === "match" ? rule.regex : rule.begin, rule);
        if (best && (best as { match: RegExpExecArray }).match.index === pos) break;
      }
      if (close && frame.rule?.endLast) {
        const match = search(close);
        if (match && (!best || match.index < (best as { match: RegExpExecArray }).match.index)) best = { match, rule: null };
      }
      if (!best) break;
      const { match, rule } = best as { match: RegExpExecArray; rule: Rule | null };
      const start = match.index;
      const end = start + match[0].length;
      emit(pos, start, frame.content);

      if (rule === null) {
        // The region closes.
        emitMatch(match, frame.scopes, frame.rule?.closeCaptures ?? {});
        // One that closes before anything, where it opened, would open there again for ever.
        const stuck = began.get(frame) === end;
        frame = frame.parent ?? frame;
        pos = end;
        if (stuck && pos < text.length) {
          emit(pos, pos + 1, frame.content);
          pos += 1;
        }
        continue;
      }
      const scopes = rule.name ? [...frame.content, ...split(rule.name)] : frame.content;
      if (rule.kind === "match") {
        emitMatch(match, scopes, rule.captures);
        if (end === start) {
          // Nothing consumed: move on so the line always ends.
          emit(pos, pos + 1, frame.content);
          pos += 1;
        } else {
          pos = end;
        }
        continue;
      }
      emitMatch(match, scopes, rule.beginCaptures);
      const content = rule.contentName ? [...scopes, ...split(rule.contentName)] : scopes;
      const opened = new Frame(rule, this.#close(rule, match), scopes, content, rule.patterns(), frame);
      // A region that opens without consuming anything at the same place again would loop.
      if (end === start && frame.rule === rule) {
        emit(pos, pos + 1, frame.content);
        pos += 1;
        continue;
      }
      began.set(opened, start);
      frame = opened;
      pos = end;
    }
    if (pos < line.length) emit(pos, line.length, frame.content);
    return { tokens, state: new LineState(frame) };
  }
}

/** `"a b"` as two scopes. */
function split(name: string): string[] {
  return name.split(/\s+/).filter(Boolean);
}
